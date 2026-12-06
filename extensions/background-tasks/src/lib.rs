//! Durable background shell jobs: `bg_run`, `bg_status`, `bg_logs`, `bg_kill`, `/tasks`.

mod active_work;
mod command;
mod identity;
mod launch;
mod notify;
mod panel;
mod process;
mod registry;
mod task;
mod tools;
mod ui;

#[cfg(test)]
mod notify_tests;
#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod protocol_tests;
#[cfg(test)]
mod test_host;
#[cfg(test)]
mod tests;

use std::process::ExitCode;
use std::sync::Arc;

use pi_ext_sdk::prelude::*;
use serde::Deserialize;

use registry::Registry;

/// The extension's name, and its first argument of `pi-rust-ext`.
pub const NAME: &str = "background-tasks";
const POLICY_SECTION: &str = "pi_background_shell_policy";
const POLICY: &str = "Use bg_run for long commands. Continue independent work or end the turn; <background-task-notification> reports terminal state. Do not sleep or poll bg_status/bg_logs to wait. Tasks stop on session switch, and on quit outside RPC mode; in RPC mode they outlive pi restarts.";

/// `pi-rust-ext background-tasks`: the extension, whose tasks start through `--launch`, outside
/// pi's process tree; `--launch <task dir> <cwd> <command>` starts one task and exits.
pub fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(2).is_some_and(|flag| flag == launch::FLAG) {
        return launch::main(&args[3..]);
    }
    let registry =
        std::env::current_exe().map_or_else(|_| Registry::default(), Registry::with_launcher);
    build(registry).run()
}

#[cfg(feature = "abi")]
fn run_command(_library: &std::path::Path, args: &[String]) -> ExitCode {
    match args {
        [flag, args @ ..] if flag == launch::FLAG => launch::main(
            &args
                .iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>(),
        ),
        _ => launch::main(&[]),
    }
}

#[cfg(feature = "abi")]
pi_ext_abi::export_extension!(|_, _| extension());

#[cfg(feature = "abi")]
pi_ext_abi::export_runner!(run_command);

/// Binds the registry to the session directory and starts the monitor, once.
pub(crate) fn ensure(host: &Host, snapshot: &Snapshot, registry: &Arc<Registry>) {
    if !registry.is_bound() {
        let session = snapshot
            .session_id
            .clone()
            .or_else(|| host.snapshot().and_then(|s| s.session_id.clone()));
        registry.bind(task::session_dir(&host.agent_dir(), session.as_deref()));
    }
    ui::spawn_monitor(host.clone(), registry.clone());
}

#[derive(Deserialize, Default)]
struct ShutdownEvent {
    #[serde(default)]
    reason: String,
}

/// pi's mode (`tui`, `rpc`, `json`, `print`) from the event's ctx, else from `initialize`.
fn mode_of(ev: &EventCtx) -> Option<String> {
    let from_ctx = ev.snapshot().mode.clone().filter(|mode| !mode.is_empty());
    from_ctx.or_else(|| {
        let init = ev.host().init()?;
        Some(init.mode).filter(|mode| !mode.is_empty())
    })
}

/// The extension with tasks that start in this process (no launcher).
pub fn extension() -> Extension {
    build(Registry::default())
}

fn build(registry: Registry) -> Extension {
    let registry = Arc::new(registry);
    let ext = Extension::new(NAME);
    let ext = tools::register(ext, registry.clone());
    let ext = command::register(ext, registry.clone());
    let sync = registry.clone();
    let (start, shutdown, surface) = (registry.clone(), registry.clone(), registry);
    ext.on("before_agent_start", |_ev: EventCtx| async move {
        Ok(EventReply::section(POLICY_SECTION, POLICY))
    })
    .on("session_shutdown", move |ev: EventCtx| {
        let registry = shutdown.clone();
        async move {
            let event: ShutdownEvent = ev.event_as().unwrap_or_default();
            let file = ev.snapshot().session_file.as_deref();
            let resumable = file.is_some_and(|file| !file.is_empty());
            let keep = registry::keeps_survivors(&event.reason, mode_of(&ev).as_deref(), resumable);
            let stopped = registry.shutdown(&event.reason, keep).await;
            if stopped > 0 {
                pi_ext_sdk::info!("stopped {stopped} background task(s) on {}", event.reason);
            }
            let kept = registry.running().len();
            if kept > 0 {
                pi_ext_sdk::info!(
                    "{kept} background task(s) keep running; the next start of this session adopts them"
                );
            }
            Ok(())
        }
    })
    .on_start(move |host: Host| {
        let registry = start.clone();
        async move {
            let snapshot = host.snapshot().map(|s| (*s).clone()).unwrap_or_default();
            ensure(&host, &snapshot, &registry);
            ui::refresh(&host, &registry).await
        }
    })
    .on_start(move |host: Host| active_work::serve(host, sync.clone()))
    .on_surface(move |event: SurfaceEvent, host: Host| {
        let registry = surface.clone();
        async move {
            match event {
                SurfaceEvent::Resize { .. } if event.widget_key() == Some(ui::WIDGET) => {
                    ui::refresh(&host, &registry).await
                }
                _ => Ok(()),
            }
        }
    })
}
