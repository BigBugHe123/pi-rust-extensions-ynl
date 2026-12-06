#![allow(unsafe_code)]

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use pi_ext_sdk::{Extension, ToolCtx, ToolSpec};

use super::*;
use crate::{CLOSED, NOTIFICATION, close, register_tools, start};

type Output = mpsc::Sender<(u32, u64)>;

extern "C" fn record(context: usize, kind: u32, id: u64, _: Bytes, _: Bytes) -> i32 {
    status(|| {
        let output = unsafe { &*std::ptr::with_exposed_provenance::<Output>(context) };
        output.send((kind, id)).ok()
    })
}

extern "C" fn record_registration(context: usize, name: Bytes, api: ToolApi) -> i32 {
    status(|| {
        let registration =
            unsafe { &mut *std::ptr::with_exposed_provenance_mut::<Option<ToolApi>>(context) };
        if unsafe { name.read()? } != b"wait" {
            return None;
        }
        *registration = Some(api);
        Some(())
    })
}

struct CloseOnDrop(u64);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        close(self.0);
    }
}

static FREES: AtomicUsize = AtomicUsize::new(0);

extern "C" fn free_test_args(args: Bytes) {
    free_result(args);
    FREES.fetch_add(1, Ordering::Relaxed);
}

fn extension(_: &Path, _: &Path) -> Extension {
    assert_eq!(std::thread::current().name(), Some("pi-extension"));
    Extension::new("test").tool(
        ToolSpec::new("wait", "Wait for cancellation"),
        |args: Value, ctx: ToolCtx| async move {
            assert!(tokio::runtime::Handle::try_current().is_ok());
            assert_eq!(ctx.host().process_id(), Some(std::process::id()));
            ctx.update("working")?;
            if args["wait"] != false {
                ctx.cancelled().await;
            }
            Ok(format!(
                "{} {}",
                ctx.tool_call_id(),
                args["text"].as_str().unwrap()
            ))
        },
    )
}

#[test]
fn registered_tool_owns_arguments_and_polls_a_result_after_cancellation() {
    let (sender, receiver) = mpsc::channel::<(u32, u64)>();
    let context = std::ptr::from_ref(&sender).expose_provenance();
    let path = Bytes::borrow(b".");
    let instance = unsafe { start(path, path, record, context, extension) };
    assert_ne!(instance, 0);
    let guard = CloseOnDrop(instance);

    let mut api: Option<ToolApi> = None;
    let registration = std::ptr::from_mut(&mut api).expose_provenance();
    assert_eq!(
        register_tools(instance, record_registration, registration),
        0
    );
    let api = api.expect("tool registered");
    let args = own(r#"{"text":"参数"}"#.as_bytes().to_vec());
    let handle = unsafe { (api.execute)(api.key, Bytes::borrow(b"id"), args, free_test_args) };
    assert_ne!(handle.id, 0);
    assert_eq!(FREES.load(Ordering::Relaxed), 1);
    assert_eq!((api.poll)(handle).status, 0);
    assert_eq!((api.set_waker)(handle, 41), 0);
    (api.cancel)(handle);
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap().0,
        NOTIFICATION
    );
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
        (TOOL_READY, 41)
    );
    let result = (api.poll)(handle);
    let value: Value = serde_json::from_slice(unsafe { result.payload.read() }.unwrap()).unwrap();
    (api.free_result)(result.payload);
    assert_eq!(result.status, 1);
    assert_eq!(value["content"][0]["text"], "id 参数");
    (api.destroy)(handle);
    assert!(step(handle).is_none());
    let args = own(br#"{"text":"fast","wait":false}"#.to_vec());
    let fast = unsafe { (api.execute)(api.key, Bytes::borrow(b"id"), args, free_test_args) };
    assert_ne!(fast.id, 0);
    assert_eq!((api.set_waker)(fast, 42), 0);
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap().0,
        NOTIFICATION
    );
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
        (TOOL_READY, 42)
    );
    let result = (api.poll)(fast);
    assert_eq!(result.status, 1);
    (api.free_result)(result.payload);
    (api.destroy)(fast);
    assert_eq!(FREES.load(Ordering::Relaxed), 2);
    drop(guard);
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap().0,
        CLOSED
    );
}
