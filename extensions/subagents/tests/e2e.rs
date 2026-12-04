//! The subagents extension under the real pi binary, with `PI_BIN` pointing at a fake child pi.

#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

use pi_ext_e2e::{Run, TempDir, Turn, Value, cargo_bin, json, pi_bin_or_skip};

#[test]
fn subagent_tool_runs_child_with_session_model() {
    if pi_bin_or_skip().is_none() {
        return;
    }
    let fake_dir = TempDir::new().unwrap();
    let fake = common::fake_pi(
        fake_dir.path(),
        &common::scripted_events("main is in src/main.rs"),
        0,
    );
    let output = Run::new(cargo_bin("pi-rust-ext", "pi-rust-ext"))
        .args(["subagents"])
        .env("PI_BIN", fake.display().to_string())
        .turns([
            Turn::tool_call("subagent", json!({"agent": "explore", "task": "Find main"})),
            Turn::text("Done."),
        ])
        .prompt("Where is main?")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    assert_eq!(
        output.tool_result_text("subagent").as_deref(),
        Some("main is in src/main.rs"),
        "{}",
        output.stderr
    );
    assert!(!output.tool_updates("subagent").is_empty());
    assert!(output.tool_names(0).contains(&"subagent".to_string()));
    assert!(output.system_prompt(0).contains("## Subagents"));
    let args = std::fs::read_to_string(fake_dir.path().join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let model = args
        .iter()
        .position(|a| *a == "--model")
        .map(|i| args[i + 1]);
    assert_eq!(model, Some("mock/mock-model"));
    let env = std::fs::read_to_string(fake_dir.path().join("env")).unwrap();
    assert!(env.contains("PI_TODO_SCOPE="), "{env}");
    assert_eq!(output.final_text(), "Done.");
}

#[test]
fn run_action_passes_validation_and_parallel_tasks_report_a_batch() {
    if pi_bin_or_skip().is_none() {
        return;
    }
    let fake_dir = TempDir::new().unwrap();
    let fake = common::fake_pi(fake_dir.path(), &common::scripted_events("ok"), 0);
    let output = Run::new(cargo_bin("pi-rust-ext", "pi-rust-ext"))
        .args(["subagents"])
        .env("PI_BIN", fake.display().to_string())
        .turns([
            Turn::tool_call(
                "subagent",
                json!({"action": "run", "agent": "explore", "task": "Find main"}),
            ),
            Turn::tool_call(
                "subagent",
                json!({"tasks": [{"task": "one"}, {"agent": "build", "task": "two"}]}),
            ),
            Turn::text("Done."),
        ])
        .prompt("Where is main?")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    let results = output.tool_results("subagent");
    assert_eq!(results.len(), 2, "{}", output.stderr);
    assert_ne!(results[0]["isError"], true, "{}", results[0]);
    assert_eq!(results[0]["result"]["content"][0]["text"], "ok");
    // pi passes the batch fields through to the `tool_execution_end` event that Paseo reads.
    let details = &results[1]["result"]["details"];
    assert_eq!(details["status"], "batch", "{details}");
    let children = details["children"].as_array().unwrap();
    let agents: Vec<&Value> = children.iter().map(|c| &c["agent"]).collect();
    assert_eq!(agents, [&json!("explore"), &json!("build")]);
    for (child, run) in children.iter().zip(details["runs"].as_array().unwrap()) {
        assert_eq!(child["status"], "completed", "{child}");
        assert_eq!(child["sessionFile"], run["sessionFile"], "{child}");
    }
}

#[test]
fn real_child_writes_its_session_file() {
    let Some(pi) = pi_bin_or_skip() else {
        return;
    };
    let keep = TempDir::new().unwrap();
    let copy = keep.path().join("session.jsonl");
    let wrapper = keep.path().join("child-pi");
    let script = format!(
        "#!/bin/sh\n'{}' \"$@\"\ncode=$?\nprev=\nfor a in \"$@\"; do [ \"$prev\" = --session ] && cp \"$a\" '{}'; prev=$a; done\nexit $code\n",
        pi.display(),
        copy.display()
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Run::new(cargo_bin("pi-rust-ext", "pi-rust-ext"))
        .args(["subagents"])
        .env("PI_BIN", wrapper.display().to_string())
        .turns([
            Turn::tool_call("subagent", json!({"agent": "explore", "task": "Find main"})),
            Turn::text("main is in src/main.rs"),
            Turn::text("Done."),
        ])
        .prompt("Where is main?")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    assert_eq!(
        output.tool_result_text("subagent").as_deref(),
        Some("main is in src/main.rs"),
        "{}",
        output.stderr
    );
    let session = std::fs::read_to_string(&copy).unwrap();
    let entries: Vec<serde_json::Value> = session
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(entries[0]["type"], "session");
    let message_of = |role: &str| {
        entries
            .iter()
            .find(|e| e["message"]["role"] == role)
            .map(|e| e["message"]["content"][0]["text"].clone())
    };
    assert_eq!(message_of("user"), Some(json!("Find main")), "{session}");
    assert_eq!(
        message_of("assistant"),
        Some(json!("main is in src/main.rs")),
        "{session}"
    );
}

#[test]
fn configured_profile_runs_under_the_abi_plugin_and_real_child() {
    let Some(library) = std::env::var_os("PI_SUBAGENTS_TEST_LIBRARY") else {
        return;
    };
    let pi =
        pi_bin_or_skip().expect("real pi is required when a subagents test library is supplied");
    let library = std::fs::read(library).expect("read the subagents library");
    let selected = TempDir::new().unwrap();
    let selected_dir = selected.path().join("selected-review");
    std::fs::create_dir(&selected_dir).unwrap();
    let selected_path = selected_dir.join("SKILL.md");
    std::fs::write(
        &selected_path,
        "---\nname: selected-review\ndescription: Review the selected code.\n---\nSelected.",
    )
    .unwrap();
    let selected_extension = selected.path().join("selected.js");
    let prompt_extension = |marker: &str| {
        format!(
            r#"export default function (pi) {{
        pi.on("before_agent_start", (event) => ({{ systemPrompt: event.systemPrompt + "\n{marker}" }}));
    }}"#
        )
    };
    std::fs::write(
        &selected_extension,
        prompt_extension("Selected extension marker"),
    )
    .unwrap();
    let output = Run::without_package()
        .pi(pi)
        .file_bytes(
            "agent/extensions/subagents/libpi_ext_subagents.dylib",
            library,
        )
        .file(
            "agent/extensions/subagents/package.json",
            json!({"name": "subagents", "pi": {"extensions": ["./libpi_ext_subagents.dylib"]}})
                .to_string(),
        )
        .file(
            "agent/extensions/unselected.js",
            prompt_extension("Unselected extension marker"),
        )
        .file(
            "agent/skills/unselected-review/SKILL.md",
            "---\nname: unselected-review\ndescription: An unrelated review.\n---\nUnselected.",
        )
        .file(
            "agent/ext/subagents/agents/explore.md",
            format!(
                "---
name: explore
description: Inspect the selected code.
tools: read
load_skills: true
skills: [selected-review]
skill_paths: [{}]
load_extensions: true
extensions: [selected]
extension_paths: [{}]
mcp: 'off'
codemode: 'off'
inherit_context: true
prompt_mode: append
max_turns: 2
---
Speak in compact sentences.
",
                json!(selected_path),
                json!(selected_extension)
            ),
        )
        .turns([
            Turn::tool_call(
                "subagent",
                json!({"agent": "explore", "task": "Inspect the target."}),
            ),
            Turn::text("Child ran."),
            Turn::text("Finished."),
        ])
        .prompt("Parent-only context marker")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    assert_eq!(
        output.tool_result_text("subagent").as_deref(),
        Some("Child ran."),
        "{}",
        output.stderr
    );
    let request = &output.requests[1];
    assert!(request.to_string().contains("Parent-only context marker"));
    assert!(request.to_string().contains("Inspect the target."));
    assert!(request.to_string().contains("Speak in compact sentences."));
    assert!(
        output.system_prompt(1).contains("selected-review"),
        "{}",
        output.system_prompt(1)
    );
    assert!(!output.system_prompt(1).contains("unselected-review"));
    assert!(
        output
            .system_prompt(0)
            .contains("Unselected extension marker")
    );
    assert!(
        output
            .system_prompt(1)
            .contains("Selected extension marker")
    );
    assert!(
        !output
            .system_prompt(1)
            .contains("Unselected extension marker")
    );
    assert_eq!(output.tool_names(1), ["read"]);
}
