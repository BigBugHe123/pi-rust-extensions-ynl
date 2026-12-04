//! The `subagent` tool: one task, parallel `tasks`, foreground or `async` background runs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use pi_ext_sdk::prelude::*;
use serde::Deserialize;
use tokio::sync::{Notify, Semaphore};

use crate::actions::{
    add_batch_fields, call_details, collect, list_agents, report_when_done, status, stop,
};
use crate::agent::AgentDef;
use crate::app::App;
use crate::command::{Inherit, Overrides, pi_binary};
use crate::jobs::{self, Job, Launch, Started};
use crate::render;
use crate::runs::Status;
use crate::store;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Params {
    pub action: Option<String>,
    pub agent: Option<String>,
    pub task: Option<String>,
    pub tasks: Option<Value>,
    #[serde(rename = "async")]
    pub background: Option<bool>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub cwd: Option<String>,
    pub id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskParam {
    agent: Option<String>,
    task: String,
    model: Option<String>,
    thinking: Option<String>,
    cwd: Option<String>,
}

pub fn spec() -> ToolSpec {
    let task = json!({
        "type": "object",
        "properties": {
            "agent": { "type": "string" },
            "task": { "type": "string" },
            "model": { "type": "string" },
            "thinking": { "type": "string" },
            "cwd": { "type": "string" }
        },
        "required": ["task"]
    });
    ToolSpec::new(
        "subagent",
        "Run tasks in child pi agents. They do not see this conversation, so state each task's paths, goals, and \
constraints. `tasks` run in parallel; `async: true` runs in the background and the result arrives as a message.",
    )
    .label("Subagent")
    .parameters(json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["list", "status", "stop"], "description": "Omit to run `task` or `tasks`" },
            "agent": { "type": "string", "description": "Default explore" },
            "task": { "type": "string" },
            "tasks": { "type": "array", "items": task },
            "async": { "type": "boolean" },
            "model": { "type": "string", "description": "provider/id" },
            "thinking": { "type": "string", "description": "off|minimal|low|medium|high|xhigh|max" },
            "cwd": { "type": "string" },
            "id": { "type": "string" }
        }
    }))
    .prompt_snippet("Delegate tasks to child agents")
}

pub async fn execute(app: App, params: Params, ctx: ToolCtx) -> Result<ToolResult> {
    let host = ctx.host().clone();
    match params.action.as_deref().unwrap_or("run") {
        "list" => Ok(list_agents(&app.agents(&host))),
        "status" => Ok(status(&app, params.id.as_deref())),
        "stop" => Ok(stop(&app, params.id.as_deref())),
        "run" => run(app, params, ctx).await,
        other => Ok(ToolResult::error(format!(
            "Unknown action \"{other}\". Use list, status, or stop, or omit action to run."
        ))),
    }
}

/// Drops `action: "run"` before pi validates the call, because the schema does not list it:
/// Paseo shows a run only when the call has no `action`. Older prompts still send it.
pub fn prepare(mut args: Value) -> Value {
    if args["action"] == "run"
        && let Some(object) = args.as_object_mut()
    {
        object.remove("action");
    }
    args
}

/// `rel` joined to the session cwd; refuses paths that resolve outside it.
pub fn child_cwd(cwd: &Path, rel: &str) -> std::result::Result<std::path::PathBuf, String> {
    use std::path::Component;
    let mut dir = cwd.to_path_buf();
    for part in Path::new(rel).components() {
        match part {
            Component::Normal(name) => dir.push(name),
            Component::ParentDir => {
                dir.pop();
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => dir = part.as_os_str().into(),
        }
    }
    let escapes = match (dir.canonicalize(), cwd.canonicalize()) {
        (Ok(real), Ok(real_cwd)) => !real.starts_with(real_cwd),
        _ => false,
    };
    if !dir.starts_with(cwd) || escapes {
        return Err(format!("cwd \"{rel}\" is outside the session cwd."));
    }
    Ok(dir)
}

/// The jobs of a call and its mode: `parallel` for `tasks`, else `single`.
fn jobs_of(
    params: &Params,
    agents: &[AgentDef],
    cwd: &Path,
) -> std::result::Result<(Vec<Job>, &'static str), String> {
    let tasks: Vec<TaskParam> = match &params.tasks {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(text)) => {
            serde_json::from_str(text).map_err(|e| format!("tasks: {e}"))?
        }
        Some(value) => serde_json::from_value(value.clone()).map_err(|e| format!("tasks: {e}"))?,
    };
    let mode = if tasks.is_empty() {
        "single"
    } else {
        "parallel"
    };
    let mut wanted: Vec<TaskParam> = tasks;
    if wanted.is_empty() {
        let task = params
            .task
            .clone()
            .filter(|t| !t.trim().is_empty())
            .ok_or("Pass `task` or `tasks`.")?;
        wanted.push(TaskParam {
            agent: None,
            task,
            model: None,
            thinking: None,
            cwd: None,
        });
    }
    let default_agent = params.agent.clone().unwrap_or_else(|| "explore".into());
    let jobs = wanted
        .into_iter()
        .map(|t| {
            let name = t.agent.unwrap_or_else(|| default_agent.clone());
            let agent = agents
                .iter()
                .find(|a| a.name == name)
                .cloned()
                .ok_or_else(|| {
                    let names: Vec<&str> = agents.iter().map(|a| a.name.as_str()).collect();
                    format!("Unknown agent \"{name}\". Available: {}.", names.join(", "))
                })?;
            let dir = match t.cwd.or_else(|| params.cwd.clone()) {
                Some(d) => child_cwd(cwd, &d)?,
                None => cwd.to_path_buf(),
            };
            Ok(Job {
                agent,
                task: t.task,
                overrides: Overrides {
                    model: t
                        .model
                        .or_else(|| params.model.clone())
                        .filter(|m| !m.is_empty()),
                    thinking: t
                        .thinking
                        .or_else(|| params.thinking.clone())
                        .filter(|m| !m.is_empty()),
                },
                cwd: dir,
            })
        })
        .collect::<std::result::Result<Vec<Job>, String>>()?;
    Ok((jobs, mode))
}

fn parent_context(branch: Vec<Value>) -> String {
    use std::fmt::Write;
    let mut transcript = String::from("Parent conversation for reference:\n");
    for entry in branch {
        let (label, content) = if entry["type"] == "compaction" {
            ("summary", &entry["summary"])
        } else {
            let message = &entry["message"];
            let Some(role @ ("user" | "assistant" | "toolResult")) = message["role"].as_str()
            else {
                continue;
            };
            (role, &message["content"])
        };
        if let Some(text) = content.as_str() {
            let _ = writeln!(transcript, "\n{label}: {text}");
        } else if let Some(parts) = content.as_array() {
            for text in parts
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
            {
                let _ = writeln!(transcript, "\n{label}: {text}");
            }
        }
    }
    transcript
}

async fn run(app: App, params: Params, ctx: ToolCtx) -> Result<ToolResult> {
    let host = ctx.host().clone();
    let config = app.config(&host);
    let cwd = ctx.snapshot().cwd_path();
    let cwd = if cwd.as_os_str().is_empty() {
        host.cwd()
    } else {
        cwd
    };
    let (jobs, mode) = match jobs_of(&params, &app.agents(&host), &cwd) {
        Ok((jobs, _)) if jobs.len() > config.max_tasks => {
            return Ok(ToolResult::error(format!(
                "At most {} tasks per call.",
                config.max_tasks
            )));
        }
        Ok(found) => found,
        Err(message) => return Ok(ToolResult::error(message)),
    };
    let background = params.background.unwrap_or_else(|| {
        jobs.iter().any(|job| {
            job.agent
                .runtime
                .background
                .unwrap_or(config.async_by_default)
        })
    });
    let codemode_active = if jobs
        .iter()
        .any(|job| job.agent.runtime.codemode.as_deref() == Some("inherit"))
    {
        match host.active_tools().await {
            Ok(tools) => tools.iter().any(|tool| tool == "codemode"),
            Err(error) => {
                return Ok(ToolResult::error(format!(
                    "Cannot read parent tools: {error}"
                )));
            }
        }
    } else {
        false
    };
    let context = if jobs
        .iter()
        .any(|job| job.agent.runtime.inherit_context == Some(true))
    {
        match host.branch(None).await {
            Ok(branch) => Some(parent_context(branch)),
            Err(error) => {
                return Ok(ToolResult::error(format!(
                    "Cannot read parent session context: {error}"
                )));
            }
        }
    } else {
        None
    };
    let runs_root = store::runs_root(&host.agent_dir());
    store::prune(&runs_root, store::RETENTION);
    let program = match config.pi_bin.as_deref().filter(|path| !path.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => host
            .extension_runner()
            .map_or_else(|| pi_binary(None), |runner| runner.program().to_owned()),
    };
    let launch = Launch {
        program,
        parent: Inherit {
            model: ctx.snapshot().model_ref(),
            thinking: ctx.snapshot().thinking_level.clone(),
            context,
            codemode_active,
        },
        extra_args: config.extra_args.clone(),
        parent_address: config
            .messaging
            .then(|| crate::messaging::own_address(&host))
            .flatten(),
        runs_root,
        keep: config.max_recent_runs,
        limit: Arc::new(Semaphore::new(config.max_parallel)),
        changed: Arc::new(Notify::new()),
    };
    let detached = if background {
        crate::detached::launch(&app, &ctx, &launch, &jobs, mode).await
    } else {
        None
    };
    let jobs = if detached.is_some() { Vec::new() } else { jobs };
    let started: Vec<Started> = jobs
        .into_iter()
        .map(|job| {
            let cancel = if background {
                CancellationToken::new()
            } else {
                ctx.cancel_token().child_token()
            };
            jobs::start(&app, &host, &launch, job, background, cancel)
        })
        .collect();
    let ids: Vec<String> =
        detached.unwrap_or_else(|| started.iter().map(|s| s.id.clone()).collect());
    if background {
        let runs = collect(&app, &ids);
        let async_dir = runs
            .first()
            .map(|run| run.dir().to_path_buf())
            .unwrap_or_default();
        app.start_widget(&host);
        if !started.is_empty() {
            store::write_status(&async_dir, &runs);
            tokio::spawn(report_when_done(
                app.clone(),
                host,
                mode,
                async_dir.clone(),
                started,
            ));
        }
        let text = format!(
            "Started {} background subagent run(s): {}. The results arrive as a message when they finish; \
use action status with an id to check progress.",
            ids.len(),
            ids.join(", ")
        );
        let mut details = call_details(&runs, mode);
        details["results"] = json!([]);
        details["asyncId"] = json!(ids[0]);
        details["asyncDir"] = json!(async_dir);
        return Ok(ToolResult::text(text).details(details));
    }
    let mut handles: Vec<_> = started.into_iter().map(|s| s.handle).collect();
    let mut last_update = String::new();
    while !handles.iter().all(|h| h.is_finished()) {
        tokio::select! {
            _ = launch.changed.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
        let runs = collect(&app, &ids);
        let text = render::progress_text(&runs);
        if text != last_update {
            ctx.update(ToolResult::text(text.clone()).details(call_details(&runs, mode)))?;
            last_update = text;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    for handle in handles.drain(..) {
        let _ = handle.await;
    }
    let runs = collect(&app, &ids);
    let failed = runs.iter().all(|r| r.status != Status::Completed);
    let mut details = call_details(&runs, mode);
    if mode == "parallel" {
        add_batch_fields(&mut details, &runs);
    }
    let result = ToolResult::text(render::final_text(&runs)).details(details);
    Ok(if failed { result.failed() } else { result })
}
