//! Protocol-level runs against a fake `pi` that replays a scripted JSON event stream.

#![cfg(unix)]

mod common;

use std::time::Duration;

use common::{TestHost, ctx, dirs, scripted_events};
use serde_json::{Value, json};

fn execute(params: Value, cwd: &std::path::Path) -> Value {
    json!({ "toolCallId": "c1", "name": "subagent", "params": params, "ctx": ctx(cwd) })
}

fn scope_events(host: &TestHost) -> Vec<Value> {
    let emits = host.seen_of("events.emit").into_iter();
    emits
        .filter(|e| e["channel"] == "todo:scope")
        .map(|e| e["data"].clone())
        .collect()
}

#[tokio::test]
async fn foreground_run_streams_and_inherits_model() {
    let d = dirs(&scripted_events("Found main at src/main.rs:3"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "agent": "explore", "task": "Find main" });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    let result = &response["result"];
    assert_eq!(result["content"][0]["text"], "Found main at src/main.rs:3");
    assert!(result.get("isError").is_none(), "{result}");
    let details = &result["details"];
    let run = &details["runs"][0];
    assert_eq!(run["status"], "completed");
    let id = run["id"].as_str().unwrap();
    let session_file = d
        .agent
        .join(format!("ext/subagents/runs/{id}/session.jsonl"));
    let session = session_file.display().to_string();
    assert_eq!(run["sessionFile"], session);
    assert_eq!(details["mode"], "single");
    assert_eq!(details["runId"], id);
    assert_eq!(
        details["results"],
        json!([{ "index": 0, "agent": "explore", "exitCode": 0, "success": true, "sessionFile": session }])
    );
    assert_eq!(run["turns"], 1);
    assert_eq!(run["tools"].as_array().unwrap().len(), 2);
    let updates = host.seen_of("tool.update");
    assert!(!updates.is_empty());
    let last = updates.last().unwrap()["partial"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(last.contains("explore: Find main"), "{last}");

    let args = std::fs::read_to_string(d.fake.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let flag = |name: &str| args.iter().position(|a| *a == name).map(|i| args[i + 1]);
    assert_eq!(flag("--model"), Some("mock/parent-model"));
    assert_eq!(flag("--thinking"), Some("high"));
    assert_eq!(flag("--tools"), Some("read,grep,find,ls,todo"));
    assert_eq!(flag("--session"), Some(session.as_str()));
    assert!(!args.contains(&"--no-session"));
    let env = std::fs::read_to_string(d.fake.join("env")).unwrap();
    assert!(env.contains(&format!("PI_TODO_SCOPE={id}")), "{env}");
    let cwd = std::fs::read_to_string(d.fake.join("cwd")).unwrap();
    assert_eq!(
        std::fs::canonicalize(cwd.trim()).unwrap(),
        std::fs::canonicalize(&d.cwd).unwrap()
    );

    let scopes = scope_events(&host);
    assert_eq!(scopes.first().unwrap()["status"], "running");
    assert!(
        scopes
            .iter()
            .any(|s| s["state"]["tasks"][0]["subject"] == "scan")
    );
    assert_eq!(scopes.last().unwrap()["status"], "completed");
    assert!(scopes.iter().all(|s| s["scope"] == id));

    let lifecycle: Vec<Value> = host
        .seen_of("events.emit")
        .into_iter()
        .filter(|e| {
            e["channel"]
                .as_str()
                .is_some_and(|c| c.starts_with("subagents:"))
        })
        .collect();
    assert_eq!(lifecycle.len(), 2, "{lifecycle:?}");
    assert_eq!(lifecycle[0]["channel"], "subagents:start");
    assert_eq!(
        lifecycle[0]["data"],
        json!({ "agentId": id, "agentType": "explore" })
    );
    assert_eq!(lifecycle[1]["channel"], "subagents:stop");
    assert_eq!(lifecycle[1]["data"]["agentId"], id);
    assert_eq!(lifecycle[1]["data"]["agentType"], "explore");
    assert_eq!(lifecycle[1]["data"]["status"], "completed");
    assert_eq!(
        lifecycle[1]["data"]["lastAssistantMessage"],
        "Found main at src/main.rs:3"
    );
    host.finish().await;
}

#[tokio::test]
async fn background_run_reports_with_message_and_widget() {
    let d = dirs(&scripted_events("Background answer"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "agent": "advisor", "task": "Review the plan", "async": true });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("Started 1 background subagent run"),
        "{text}"
    );
    let details = &response["result"]["details"];
    let id = details["runs"][0]["id"].as_str().unwrap().to_owned();
    let dir = d.agent.join(format!("ext/subagents/runs/{id}"));
    let session = dir.join("session.jsonl").display().to_string();
    assert_eq!(details["mode"], "single");
    assert_eq!(details["results"], json!([]));
    assert_eq!(details["asyncId"], id.as_str());
    assert_eq!(details["asyncDir"], dir.display().to_string());
    let message = host.until_method("session.sendMessage").await;
    assert_eq!(message["customType"], "subagent-notify");
    assert_eq!(message["triggerTurn"], true);
    assert_eq!(message["deliverAs"], "followUp");
    assert_eq!(message["details"]["runs"][0]["id"], id.as_str());
    let content = message["content"].as_str().unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(
        lines[..3],
        [
            format!("Background task completed: **advisor** ({id})"),
            format!("Retention-managed async directory: {}", dir.display()),
            format!("Session file: {session}"),
        ]
    );
    assert!(content.contains("Background answer"), "{content}");
    assert_eq!(
        status_file(&dir),
        json!({ "state": "complete", "steps": [{ "agent": "advisor", "status": "completed", "sessionFile": session }] })
    );
    let widgets = host.seen_of("ui.setWidget");
    assert!(widgets.iter().any(|w| w["key"] == "subagents"
        && w["lines"].as_array().is_some_and(|l| {
            l.iter()
                .any(|x| x.as_str().unwrap_or("").contains("advisor"))
        })));
    assert!(
        widgets.last().unwrap()["lines"].is_null(),
        "widget clears when runs end"
    );
    host.finish().await;
}

#[tokio::test]
async fn parallel_tasks_return_sections() {
    let d = dirs(&scripted_events("ok"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "tasks": [{ "task": "one" }, { "agent": "build", "task": "two" }] });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("## [1] explore: one") && text.contains("## [2] build: two"),
        "{text}"
    );
    let details = &response["result"]["details"];
    assert_eq!(details["runs"].as_array().unwrap().len(), 2);
    assert_eq!(details["mode"], "parallel");
    assert!(details.get("runId").is_none(), "{details}");
    let rows: Vec<(Value, Value, Value)> = details["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["index"].clone(), r["agent"].clone(), r["success"].clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (json!(0), json!("explore"), json!(true)),
            (json!(1), json!("build"), json!(true))
        ]
    );
    // The edxeth/pi-subagents batch that Paseo matches: `status: "batch"` and `children`.
    let child = |run: &Value, agent: &str, task: &str| {
        let id = run["id"].as_str().unwrap();
        let session = d
            .agent
            .join(format!("ext/subagents/runs/{id}/session.jsonl"));
        assert!(session.is_file(), "{}", session.display());
        json!({ "id": id, "name": agent, "agent": agent, "task": task, "status": "completed",
            "sessionFile": session.display().to_string() })
    };
    let runs = details["runs"].as_array().unwrap();
    assert_eq!(details["status"], "batch");
    assert_eq!(
        details["children"],
        json!([
            child(&runs[0], "explore", "one"),
            child(&runs[1], "build", "two")
        ])
    );
    host.finish().await;
}

#[tokio::test]
async fn parallel_tasks_without_every_session_file_have_no_batch() {
    let d = dirs(&scripted_events("ok"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "tasks": [{ "task": "one" }, { "task": "two", "cwd": "missing" }] });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    let details = &response["result"]["details"];
    let success: Vec<Value> = details["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["success"].clone())
        .collect();
    assert_eq!(success, [json!(true), json!(false)], "{details}");
    assert!(
        details.get("status").is_none() && details.get("children").is_none(),
        "{details}"
    );
    host.finish().await;
}

#[tokio::test]
async fn background_parallel_tasks_have_no_batch() {
    let d = dirs(&scripted_events("ok"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "tasks": [{ "task": "one" }, { "task": "two" }], "async": true });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    let details = &response["result"]["details"];
    assert_eq!(details["mode"], "parallel");
    assert!(
        details.get("status").is_none() && details.get("children").is_none(),
        "{details}"
    );
    let message = host.until_method("session.sendMessage").await;
    let details = &message["details"];
    for run in details["runs"].as_array().unwrap() {
        let session = std::path::Path::new(run["sessionFile"].as_str().unwrap());
        assert!(session.is_file(), "{}", session.display());
    }
    assert!(
        details.get("status").is_none() && details.get("children").is_none(),
        "{details}"
    );
    host.finish().await;
}

#[tokio::test]
async fn schema_lists_no_run_action_and_prepare_drops_it() {
    let d = dirs(&scripted_events("x"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    let init = host.initialize(&d.agent, &d.cwd).await;
    let tools = init["tools"].as_array().unwrap();
    let tool = tools.iter().find(|t| t["name"] == "subagent").unwrap();
    let action = &tool["parameters"]["properties"]["action"];
    assert_eq!(action["enum"], json!(["list", "status", "stop"]));
    assert_eq!(action["description"], "Omit to run `task` or `tasks`");
    assert_eq!(tool["prepareArguments"], true);
    let cases = [
        (
            json!({ "action": "run", "agent": "explore", "task": "Find main" }),
            json!({ "agent": "explore", "task": "Find main" }),
        ),
        (
            json!({ "action": "status", "id": "sa1" }),
            json!({ "action": "status", "id": "sa1" }),
        ),
        (
            json!({ "agent": "explore", "task": "Find main" }),
            json!({ "agent": "explore", "task": "Find main" }),
        ),
    ];
    for (id, (args, prepared)) in (1..).zip(cases) {
        host.request(
            id,
            "tool.prepare",
            json!({ "name": "subagent", "args": args }),
        )
        .await;
        assert_eq!(host.until_response(id).await["result"], prepared);
    }
    host.finish().await;
}

#[tokio::test]
async fn run_action_still_runs() {
    let d = dirs(&scripted_events("Found main at src/main.rs:3"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "action": "run", "agent": "explore", "task": "Find main" });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let result = &host.until_response(1).await["result"];
    assert_eq!(result["content"][0]["text"], "Found main at src/main.rs:3");
    assert!(result.get("isError").is_none(), "{result}");
    assert_eq!(result["details"]["mode"], "single");
    assert_eq!(result["details"]["runs"][0]["status"], "completed");
    host.finish().await;
}

fn status_file(dir: &std::path::Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("status.json")).unwrap()).unwrap()
}

#[tokio::test]
async fn stopped_background_run_updates_status_and_notifies() {
    let d = dirs(&scripted_events("never"), 30);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "agent": "explore", "task": "Slow", "async": true });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    let details = &response["result"]["details"];
    let id = details["asyncId"].as_str().unwrap().to_owned();
    let dir = std::path::PathBuf::from(details["asyncDir"].as_str().unwrap());
    let session = details["runs"][0]["sessionFile"].clone();
    assert_eq!(
        status_file(&dir),
        json!({ "state": "running", "steps": [{ "agent": "explore", "status": "running", "sessionFile": session }] })
    );
    host.request(
        2,
        "tool.execute",
        execute(json!({ "action": "stop", "id": id }), &d.cwd),
    )
    .await;
    host.until_response(2).await;
    let message = host.until_method("session.sendMessage").await;
    assert_eq!(message["customType"], "subagent-notify");
    let content = message["content"].as_str().unwrap();
    assert_eq!(
        content.lines().next().unwrap(),
        format!("Background task stopped: **explore** ({id})")
    );
    assert_eq!(message["details"]["results"][0]["success"], false);
    let status = status_file(&dir);
    assert_eq!(status["state"], "stopped");
    assert_eq!(status["steps"][0]["status"], "stopped");
    host.finish().await;
}

#[tokio::test]
async fn cancel_kills_the_child() {
    let d = dirs(&scripted_events("never"), 30);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "agent": "explore", "task": "Slow" });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    host.until_method("tool.update").await;
    let pid_file = d.fake.join("pid");
    let pid = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(pid) = std::fs::read_to_string(&pid_file) {
                if let Ok(pid) = pid.trim().parse::<u32>() {
                    break pid.to_string();
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("fake child must publish its PID before cancellation");
    host.notify("$/cancelRequest", json!({ "id": 1 })).await;
    let response = host.until_response(1).await;
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(text.starts_with("Cancelled."), "{response}");
    assert_eq!(
        response["result"]["details"]["runs"][0]["status"],
        "cancelled"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!alive.success(), "fake pi {pid} still runs");
    host.finish().await;
}

/// Runs that stay in pi (no runner binary here, or a session without an id) still end with it;
/// `tests/detached.rs` covers the detached runs that outlive it.
#[tokio::test]
async fn shutdown_kills_an_in_process_child_that_ignores_sigterm() {
    let d = dirs(&scripted_events("never"), 30);
    let script = std::fs::read_to_string(d.fake.join("fake-pi")).unwrap();
    let script = script.replacen("#!/bin/sh\n", "#!/bin/sh\ntrap '' TERM\n", 1);
    std::fs::write(d.fake.join("fake-pi"), script).unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "agent": "explore", "task": "Slow", "async": true });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    host.until_response(1).await;
    let pid_file = d.fake.join("pid");
    while !pid_file.exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let pid = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .to_owned();
    host.finish().await;
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!alive.success(), "fake pi {pid} still runs after shutdown");
}

#[test]
fn cwd_parameter_stays_inside_the_session_cwd() {
    use pi_ext_subagents::tool::child_cwd;
    let root = pi_ext_e2e::TempDir::new().unwrap();
    let cwd = root.path().join("work");
    std::fs::create_dir_all(cwd.join("sub")).unwrap();
    assert_eq!(child_cwd(&cwd, "sub").unwrap(), cwd.join("sub"));
    assert_eq!(child_cwd(&cwd, "sub/../sub").unwrap(), cwd.join("sub"));
    let inside = cwd.join("sub").display().to_string();
    assert_eq!(child_cwd(&cwd, &inside).unwrap(), cwd.join("sub"));
    for rel in ["..", "../work2", "/etc", "sub/../../x"] {
        assert!(child_cwd(&cwd, rel).is_err(), "{rel}");
    }
    std::os::unix::fs::symlink(root.path(), cwd.join("up")).unwrap();
    assert!(child_cwd(&cwd, "up").is_err());
}

#[tokio::test]
async fn unknown_agent_and_prompt_section() {
    let d = dirs(&scripted_events("x"), 0);
    let agents = d.agent.join("ext/subagents/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("seo.md"),
        "---\ndescription: >\n  SEO analyst. Audits\n  pages.\ntools: read\n---\nAudit.",
    )
    .unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let params = json!({ "agent": "nope", "task": "x" });
    host.request(1, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(1).await;
    assert_eq!(response["result"]["isError"], true);
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Available: explore, build, advisor, seo")
    );
    let event = json!({ "type": "before_agent_start", "prompt": "hi",
        "systemPromptOptions": { "sections": {}, "selectedTools": ["read", "subagent"] } });
    host.request(
        2,
        "event",
        json!({ "name": "before_agent_start", "event": event, "ctx": ctx(&d.cwd) }),
    )
    .await;
    let response = host.until_response(2).await;
    let section = response["result"]["patch"]["systemPromptOptions"]["sections"]["subagents"]
        .as_str()
        .unwrap();
    assert!(
        section.contains("`explore`") && section.contains("`advisor`"),
        "{section}"
    );
    assert!(section.contains("- `seo`: SEO analyst.\n"), "{section}");
    assert!(!section.contains("Audits"), "{section}");
    host.finish().await;
}

#[tokio::test]
async fn runs_panel_lists_runs_and_closes() {
    let d = dirs(&scripted_events("done"), 0);
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    host.request(1, "tool.execute", execute(json!({ "task": "t" }), &d.cwd))
        .await;
    host.until_response(1).await;
    host.request(
        2,
        "command.run",
        json!({ "name": "agents", "args": "runs", "ctx": ctx(&d.cwd) }),
    )
    .await;
    let custom = host.until_method("ui.custom").await;
    let lines = custom["lines"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.as_str().unwrap().contains("explore: t")),
        "{custom}"
    );
    let surface = custom["surface"].clone();
    host.notify("ui.key", json!({ "surface": surface, "data": "\r" }))
        .await;
    let mut detail = false;
    for _ in 0..10 {
        let update = host.until_method("ui.update").await;
        let lines = update["lines"].as_array().unwrap().clone();
        if lines
            .iter()
            .any(|l| l.as_str().unwrap().contains("Output:"))
        {
            detail = true;
            break;
        }
    }
    assert!(detail, "enter opens the run output");
    host.notify("ui.key", json!({ "surface": surface, "data": "\u{1b}" }))
        .await;
    host.notify("ui.key", json!({ "surface": surface, "data": "q" }))
        .await;
    let close = host.until_method("ui.close").await;
    assert_eq!(close["surface"], surface);
    host.finish().await;
}

#[tokio::test]
async fn saved_web_profile_controls_the_child_and_can_be_disabled() {
    let d = dirs(&scripted_events("custom result"), 0);
    let legacy = d.agent.join("agents");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("settings.json"), r#"{"builtInEnabled":false}"#).unwrap();
    std::fs::write(
        legacy.join("explore.md"),
        "---\nname: explore\nenabled: false\n---\n",
    )
    .unwrap();
    let settings = d.agent.join("ext/subagents.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    config["disabledBuiltIns"] = json!(["advisor"]);
    std::fs::write(&settings, config.to_string()).unwrap();
    let path = d.agent.join("ext/subagents/agents/explore.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let profile = "---
name: explore
tools: read
model: mock/profile
thinking: low
max_turns: 3
prompt_mode: replace
load_skills: false
load_extensions: false
mcp: 'on'
codemode: 'on'
";
    std::fs::write(
        &path,
        format!("{profile}enabled: true\n---\nCustom prompt\n"),
    )
    .unwrap();
    let mut host = TestHost::start(pi_ext_subagents::extension());
    host.initialize(&d.agent, &d.cwd).await;
    let call = |agent| execute(json!({"agent": agent, "task": "Check settings"}), &d.cwd);
    host.request(10, "tool.execute", call("build")).await;
    assert_eq!(
        host.until_response(10).await["result"]["content"][0]["text"],
        "custom result"
    );
    host.request(11, "tool.execute", call("advisor")).await;
    assert_eq!(host.until_response(11).await["result"]["isError"], true);
    let params = json!({ "agent": "explore", "task": "Check settings" });
    host.request(1, "tool.execute", execute(params.clone(), &d.cwd))
        .await;
    let response = host.until_response(1).await;
    assert_eq!(response["result"]["content"][0]["text"], "custom result");

    let args = std::fs::read_to_string(d.fake.join("args")).unwrap();
    for pair in [
        "--model\nmock/profile",
        "--thinking\nlow",
        "--max-turns\n3",
        "--system-prompt\nCustom prompt",
        "--no-skills",
        "--no-extensions",
        "--no-mcp",
        "--extension\nbuiltin:codemode",
        "--tools\nread,codemode",
    ] {
        assert!(args.contains(pair), "missing {pair:?} in {args:?}");
    }

    std::fs::write(
        &path,
        format!("{profile}enabled: false\n---\nCustom prompt\n"),
    )
    .unwrap();
    host.request(2, "tool.execute", execute(params, &d.cwd))
        .await;
    let response = host.until_response(2).await;
    assert_eq!(response["result"]["isError"], true);
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Unknown agent")
    );
}
