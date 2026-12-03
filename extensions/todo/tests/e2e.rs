//! The todo extension under the real pi binary: create, then list.

#![cfg(any(feature = "standalone", all(feature = "abi", any(unix, windows))))]

use pi_ext_e2e::{Run, Turn, json, pi_bin_or_skip};

#[cfg(feature = "standalone")]
#[test]
fn todo_create_then_list_in_pi() {
    if pi_bin_or_skip().is_none() {
        return;
    }
    let output = Run::new(env!("CARGO_BIN_EXE_pi-ext-todo"))
        .turns([
            Turn::tool_call(
                "todo",
                json!({ "action": "create", "subject": "Write the parser" }),
            ),
            Turn::tool_call("todo", json!({ "action": "list" })),
            Turn::text("Done."),
        ])
        .prompt("Plan the parser work")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    let results: Vec<String> = output
        .tool_results("todo")
        .iter()
        .map(|r| {
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    assert_eq!(
        results,
        [
            "Created #1: Write the parser (pending)",
            "[pending] #1 Write the parser"
        ]
    );
    assert!(output.tool_names(0).contains(&"todo".to_string()));
    assert_eq!(output.final_text(), "Done.");
}

#[cfg(all(feature = "abi", any(unix, windows)))]
#[test]
fn todo_library_loads_from_an_installed_package_manifest() {
    let Some(library) = std::env::var_os("PI_TODO_LIBRARY") else {
        return;
    };
    if pi_bin_or_skip().is_none() {
        return;
    }
    let filename = format!("待办{}", std::env::consts::DLL_SUFFIX);
    let library = std::fs::read(library).unwrap();
    let manifest = json!({"name":"todo", "pi":{"extensions":[&filename]}});
    let output = Run::without_package()
        .file("agent/extensions/todo/package.json", manifest.to_string())
        .file_bytes(format!("agent/extensions/todo/{filename}"), library)
        .file(
            "work/other.js",
            r#"export default function (pi) {
            pi.registerTool({name: "other", label: "Other", description: "Another tool",
                parameters: {type: "object"},
                execute: async () => ({content: [{type: "text", text: "other"}]})});
        }"#,
        )
        .pi_args(["-e", "./other.js"])
        .turns([
            Turn::tool_call(
                "todo",
                json!({"action":"create","subject":"Load the library"}),
            ),
            Turn::tool_call("other", json!({})),
            Turn::tool_call("todo", json!({"action":"list"})),
            Turn::text("Done."),
        ])
        .prompt("Track the work")
        .run()
        .unwrap();
    assert!(output.status.success(), "{}", output.stderr);
    assert!(
        output.tool_names(0).contains(&"todo".to_string()),
        "{}",
        output.stderr
    );
    assert_eq!(
        output.tool_results("other")[0]["result"]["content"][0]["text"],
        "other"
    );
    assert_eq!(
        output.tool_results("todo")[1]["result"]["content"][0]["text"],
        "[pending] #1 Load the library"
    );
}
