//! In-process C ABI for extensions that use the SDK dispatcher.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, LazyLock, Mutex, mpsc as sync_mpsc};
use std::thread::JoinHandle;

use pi_ext_sdk::in_process::{self, Message as TransportMessage, TransportTool};
use pi_ext_sdk::serde_json::{self, Value, json};
use pi_ext_sdk::{Error, Extension};
use tokio::sync::mpsc;

mod tool;
pub use tool::RegisterTool;

const REQUEST: u32 = 0;
const NOTIFICATION: u32 = 1;
const RESULT: u32 = 2;
const ERROR: u32 = 3;
const CANCEL: u32 = 4;
const CLOSED: u32 = 5;
const TOOL_READY: u32 = 6;

/// Borrowed bytes. The callee may read them only until the function returns.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub ptr: *const u8,
    pub len: usize,
}

impl Bytes {
    fn borrow(bytes: &[u8]) -> Self {
        Self {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
        }
    }

    #[allow(unsafe_code)]
    unsafe fn read(&self) -> Option<&[u8]> {
        if self.len == 0 {
            Some(&[])
        } else if self.ptr.is_null() || self.len > isize::MAX as usize {
            None
        } else {
            // The caller guarantees this buffer is live for the call.
            Some(unsafe { std::slice::from_raw_parts(self.ptr, self.len) })
        }
    }
}

pub type Emit = extern "C" fn(usize, u32, u64, Bytes, Bytes) -> i32;

struct Instance {
    input: mpsc::UnboundedSender<TransportMessage>,
    tools: mpsc::UnboundedSender<TransportTool>,
    names: Arc<[String]>,
    steps: HashMap<u64, Arc<tool::Step>>,
    last_step: u64,
    emit: Emit,
    context: usize,
    worker: JoinHandle<bool>,
}

#[derive(Default)]
struct Instances {
    last_id: u64,
    active: HashMap<u64, Instance>,
}

static INSTANCES: LazyLock<Mutex<Instances>> = LazyLock::new(Mutex::default);

/// # Safety
/// Both path buffers must be valid UTF-8 for the duration of the call.
/// The callback and its context must remain valid until `close` returns.
#[allow(unsafe_code)]
pub unsafe fn start(
    agent_dir: Bytes,
    cwd: Bytes,
    emit: Emit,
    context: usize,
    factory: fn(&Path, &Path) -> Extension,
) -> u64 {
    std::panic::catch_unwind(|| {
        let agent_dir = PathBuf::from(std::str::from_utf8(unsafe { agent_dir.read() }?).ok()?);
        let cwd = PathBuf::from(std::str::from_utf8(unsafe { cwd.read() }?).ok()?);
        let id = {
            let mut instances = INSTANCES.lock().ok()?;
            let id = instances.last_id.checked_add(1)?;
            instances.last_id = id;
            id
        };
        let (started, ready) = sync_mpsc::sync_channel(1);
        let (input, incoming) = mpsc::unbounded_channel();
        let (tools, tool_calls) = mpsc::unbounded_channel();
        let worker = std::thread::Builder::new()
            .name("pi-extension".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return false;
                };
                let mut published = false;
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let extension = factory(&agent_dir, &cwd);
                    let names = in_process::tool_names(&extension)
                        .map(str::to_owned)
                        .collect();
                    runtime.block_on(async {
                        if started.send(names).is_ok() {
                            published = true;
                            in_process::serve(extension, incoming, tool_calls, move |message| {
                                emit_message(emit, context, message)
                            })
                            .await;
                        }
                    });
                }));
                drop(started);
                drop(runtime);
                if published {
                    emit(context, CLOSED, 0, Bytes::borrow(&[]), Bytes::borrow(&[]));
                }
                outcome.is_ok()
            })
            .ok()?;
        let names = ready.recv().ok()?;
        INSTANCES
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .active
            .insert(
                id,
                Instance {
                    input,
                    tools,
                    names,
                    steps: HashMap::new(),
                    last_step: 0,
                    emit,
                    context,
                    worker,
                },
            );
        Some(id)
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}

fn emit_message(emit: Emit, context: usize, message: TransportMessage) -> bool {
    let (kind, id, method, payload) = match message {
        TransportMessage::Request { id, method, params } => {
            (REQUEST, id.as_u64().unwrap_or_default(), method, params)
        }
        TransportMessage::Notification { method, params } => (NOTIFICATION, 0, method, params),
        TransportMessage::Response { id, result } => {
            let Some(id) = id.as_u64() else { return false };
            match result {
                Ok(value) => (RESULT, id, String::new(), value),
                Err(error) => (ERROR, id, String::new(), error_payload(error)),
            }
        }
    };
    let Ok(payload) = serde_json::to_vec(&payload) else {
        return false;
    };
    emit(
        context,
        kind,
        id,
        Bytes::borrow(method.as_bytes()),
        Bytes::borrow(&payload),
    ) == 0
}

fn error_payload(error: Error) -> Value {
    let mut payload = json!({"code":error.code(), "message":error.message()});
    if let Some(data) = error.data() {
        payload["data"] = data.clone();
    }
    payload
}

fn enqueue(instance: u64, message: TransportMessage) -> Option<()> {
    INSTANCES
        .lock()
        .ok()?
        .active
        .get(&instance)?
        .input
        .send(message)
        .ok()
}

/// # Safety
/// Method and payload buffers must remain readable until this call returns.
#[allow(unsafe_code)]
pub unsafe fn send(instance: u64, kind: u32, id: u64, method: Bytes, payload: Bytes) -> i32 {
    status(|| {
        if kind == CANCEL {
            return enqueue(
                instance,
                TransportMessage::Notification {
                    method: "$/cancelRequest".into(),
                    params: json!({"id": id}),
                },
            );
        }
        let value: Value = serde_json::from_slice(unsafe { payload.read() }?).ok()?;
        let message = match kind {
            RESULT => TransportMessage::Response {
                id: json!(id),
                result: Ok(value),
            },
            ERROR => {
                let code = value["code"].as_i64()?;
                let mut error = Error::new(code, value["message"].as_str()?);
                if let Some(data) = value.get("data") {
                    error = error.with_data(data.clone());
                }
                TransportMessage::Response {
                    id: json!(id),
                    result: Err(error),
                }
            }
            REQUEST | NOTIFICATION => {
                let method = std::str::from_utf8(unsafe { method.read() }?).ok()?;
                if kind == REQUEST {
                    TransportMessage::Request {
                        id: json!(id),
                        method: method.to_owned(),
                        params: value,
                    }
                } else {
                    TransportMessage::Notification {
                        method: method.to_owned(),
                        params: value,
                    }
                }
            }
            _ => return None,
        };
        enqueue(instance, message)
    })
}

/// Registers the tool entry points while the callback context is live.
pub fn register_tools(instance: u64, register: RegisterTool, context: usize) -> i32 {
    status(|| {
        let names = INSTANCES.lock().ok()?.active.get(&instance)?.names.clone();
        for (index, name) in names.iter().enumerate() {
            let api = tool::ToolApi::new(instance, index);
            if register(context, Bytes::borrow(name.as_bytes()), api) != 0 {
                return None;
            }
        }
        Some(())
    })
}

fn status(run: impl FnOnce() -> Option<()> + std::panic::UnwindSafe) -> i32 {
    if std::panic::catch_unwind(run).ok().flatten().is_some() {
        0
    } else {
        -1
    }
}

/// Rejects new calls, closes the dispatcher and joins its worker.
pub fn close(id: u64) -> i32 {
    let Some(Instance {
        input,
        tools,
        steps,
        worker,
        ..
    }) = INSTANCES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .active
        .remove(&id)
    else {
        return -1;
    };
    for step in steps.values() {
        step.cancel();
    }
    drop(input);
    drop(tools);
    if matches!(worker.join(), Ok(true)) {
        0
    } else {
        -1
    }
}

/// # Safety
/// The JSON argument buffer must be readable for the duration of the call.
#[allow(unsafe_code)]
pub unsafe fn run_command(payload: Bytes, run: fn(&Path, &[String]) -> ExitCode) -> i32 {
    std::panic::catch_unwind(|| {
        let args: Vec<String> = serde_json::from_slice(unsafe { payload.read() }?).ok()?;
        let (library, args) = args.split_first()?;
        let code = run(Path::new(library), args);
        Some(if code == ExitCode::SUCCESS {
            0
        } else if code == ExitCode::from(2) {
            2
        } else {
            1
        })
    })
    .ok()
    .flatten()
    .unwrap_or(1)
}

/// Exports an optional entry point for commands that run in a separate Pi process.
#[macro_export]
macro_rules! export_runner {
    ($run:path) => {
        /// # Safety
        /// The JSON argument buffer must be readable for the duration of the call.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn pi_ext_run_command(payload: $crate::Bytes) -> i32 {
            unsafe { $crate::run_command(payload, $run) }
        }
    };
}

#[macro_export]
macro_rules! export_extension {
    ($factory:expr) => {
        /// # Safety
        /// Paths must be readable and the callback context must outlive the instance.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn pi_ext_start(
            agent_dir: $crate::Bytes,
            cwd: $crate::Bytes,
            emit: $crate::Emit,
            context: usize,
        ) -> u64 {
            unsafe { $crate::start(agent_dir, cwd, emit, context, $factory) }
        }

        /// # Safety
        /// Method and payload are borrowed for the duration of this call.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn pi_ext_send(
            instance: u64,
            kind: u32,
            id: u64,
            method: $crate::Bytes,
            payload: $crate::Bytes,
        ) -> i32 {
            unsafe { $crate::send(instance, kind, id, method, payload) }
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn pi_ext_register_tools(
            instance: u64,
            register: $crate::RegisterTool,
            context: usize,
        ) -> i32 {
            $crate::register_tools(instance, register, context)
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn pi_ext_close(id: u64) -> i32 {
            $crate::close(id)
        }
    };
}
