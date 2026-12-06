use std::sync::{Arc, Mutex};

use pi_ext_sdk::CancellationToken;
use pi_ext_sdk::in_process::TransportTool;
use pi_ext_sdk::serde_json::{self, Value};

use super::{Bytes, Emit, INSTANCES, TOOL_READY, error_payload, status};

pub type FreeBytes = extern "C" fn(Bytes);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ToolKey {
    instance: u64,
    index: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StepHandle {
    instance: u64,
    id: u64,
}

impl StepHandle {
    const INVALID: Self = Self { instance: 0, id: 0 };
}

#[repr(C)]
pub struct PollResult {
    status: u32,
    payload: Bytes,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ToolApi {
    key: ToolKey,
    execute: unsafe extern "C" fn(ToolKey, Bytes, Bytes, FreeBytes) -> StepHandle,
    poll: extern "C" fn(StepHandle) -> PollResult,
    cancel: extern "C" fn(StepHandle),
    destroy: extern "C" fn(StepHandle),
    set_waker: extern "C" fn(StepHandle, u64) -> i32,
    free_result: FreeBytes,
}

pub type RegisterTool = extern "C" fn(usize, Bytes, ToolApi) -> i32;

impl ToolApi {
    pub(super) fn new(instance: u64, index: usize) -> Self {
        Self {
            key: ToolKey { instance, index },
            execute,
            poll,
            cancel,
            destroy,
            set_waker,
            free_result,
        }
    }
}

#[derive(Default)]
struct Progress {
    result: Option<pi_ext_sdk::Result<Value>>,
    wake: Option<u64>,
}

pub(super) struct Step {
    cancel: CancellationToken,
    progress: Mutex<Progress>,
    emit: Emit,
    context: usize,
}

impl Step {
    fn complete(&self, result: pi_ext_sdk::Result<Value>) {
        let wake = {
            let Ok(mut progress) = self.progress.lock() else {
                return;
            };
            progress.result = Some(result);
            progress.wake
        };
        if let Some(wake) = wake {
            self.wake(wake);
        }
    }

    fn wake(&self, wake: u64) {
        let empty = Bytes::borrow(&[]);
        (self.emit)(self.context, TOOL_READY, wake, empty, empty);
    }

    pub(super) fn cancel(&self) {
        self.cancel.cancel();
    }
}

struct OwnedArgs(Bytes, FreeBytes);

impl Drop for OwnedArgs {
    fn drop(&mut self) {
        (self.1)(self.0);
    }
}

#[allow(unsafe_code)]
unsafe extern "C" fn execute(
    key: ToolKey,
    call_id: Bytes,
    args: Bytes,
    free_args: FreeBytes,
) -> StepHandle {
    let args = OwnedArgs(args, free_args);
    std::panic::catch_unwind(|| {
        let call_id = std::str::from_utf8(unsafe { call_id.read() }?)
            .ok()?
            .to_owned();
        let params = serde_json::from_slice(unsafe { args.0.read() }?).ok()?;
        let mut instances = INSTANCES.lock().ok()?;
        let instance = instances.active.get_mut(&key.instance)?;
        let name = instance.names.get(key.index)?.clone();
        let id = instance.last_step.checked_add(1)?;
        let step = Arc::new(Step {
            cancel: CancellationToken::new(),
            progress: Mutex::default(),
            emit: instance.emit,
            context: instance.context,
        });
        let complete = step.clone();
        instance
            .tools
            .send(TransportTool {
                name,
                call_id,
                args: params,
                cancel: step.cancel.clone(),
                complete: Box::new(move |result| complete.complete(result)),
            })
            .ok()?;
        instance.last_step = id;
        instance.steps.insert(id, step);
        Some(StepHandle {
            instance: key.instance,
            id,
        })
    })
    .ok()
    .flatten()
    .unwrap_or(StepHandle::INVALID)
}

fn step(handle: StepHandle) -> Option<Arc<Step>> {
    INSTANCES
        .lock()
        .ok()?
        .active
        .get(&handle.instance)?
        .steps
        .get(&handle.id)
        .cloned()
}

extern "C" fn poll(handle: StepHandle) -> PollResult {
    std::panic::catch_unwind(|| {
        let step = step(handle)?;
        let result = step.progress.lock().ok()?.result.take();
        Some(match result {
            None => PollResult {
                status: 0,
                payload: Bytes {
                    ptr: std::ptr::null(),
                    len: 0,
                },
            },
            Some(Ok(value)) => PollResult {
                status: 1,
                payload: own(serde_json::to_vec(&value).ok()?),
            },
            Some(Err(error)) => PollResult {
                status: 2,
                payload: own(serde_json::to_vec(&error_payload(error)).ok()?),
            },
        })
    })
    .ok()
    .flatten()
    .unwrap_or_else(|| PollResult {
        status: 2,
        payload: own(br#"{"message":"invalid extension tool execution"}"#.to_vec()),
    })
}

fn own(payload: Vec<u8>) -> Bytes {
    let len = payload.len();
    let ptr = Box::into_raw(payload.into_boxed_slice()).cast::<u8>();
    Bytes { ptr, len }
}

#[allow(unsafe_code)]
extern "C" fn free_result(payload: Bytes) {
    if !payload.ptr.is_null() {
        // The producer allocated the full slice in `own`.
        drop(unsafe {
            Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                payload.ptr.cast_mut(),
                payload.len,
            ))
        });
    }
}

extern "C" fn cancel(handle: StepHandle) {
    if let Some(step) = step(handle) {
        step.cancel();
    }
}

extern "C" fn destroy(handle: StepHandle) {
    let step = INSTANCES.lock().ok().and_then(|mut instances| {
        instances
            .active
            .get_mut(&handle.instance)?
            .steps
            .remove(&handle.id)
    });
    let Some(step) = step else { return };
    if let Ok(mut progress) = step.progress.lock() {
        progress.wake = None;
    }
}

extern "C" fn set_waker(handle: StepHandle, token: u64) -> i32 {
    status(|| {
        let step = step(handle)?;
        let ready = {
            let mut progress = step.progress.lock().ok()?;
            progress.wake = (token != 0).then_some(token);
            progress.result.is_some()
        };
        if ready && token != 0 {
            step.wake(token);
        }
        Some(())
    })
}

#[cfg(test)]
pub(super) mod tests;
