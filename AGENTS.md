# Plugin build instructions

- Build a C ABI dynamic library by default. Build an executable only when the user explicitly requests that format.
- Build one independent artifact per plugin. Build plugins into a bundle only when explicitly requested. For all plugins, build the plugin packages under `extensions/`.

## Building

Use the plugin directory name as its identifier, such as `ask-user-question`. Its Cargo package and standalone executable use `pi-ext-ask-user-question` (with `.exe` on Windows). Cargo uses underscores in the library filename, such as `libpi_ext_ask_user_question.dylib` on macOS, `libpi_ext_ask_user_question.so` on Linux, and `pi_ext_ask_user_question.dll` on Windows.

Run from the workspace root and substitute the plugin package name:

- Dynamic library — `cargo build --release --locked -p pi-ext-todo --lib`. The default `abi` feature enables C ABI exports.
- Standalone executable — `cargo build --release --locked -p pi-ext-todo --no-default-features --features standalone --bin pi-ext-todo`. Each plugin's `src/main.rs` delegates to its library entry point.
- To build the plugins into a single executable — `cargo build --release --locked -p pi-rust-ext`.

Batch independent plugins with repeated `-p` flags. Keep `plan-mode` separate from `ask-user-question`, `compactor` separate from `goal` and `background-tasks`. When building the plugins into a single executable, run that build separately from ABI-enabled library builds. Plugin dependencies use `default-features = false` so their ABI exports stay disabled. Cargo uses the `rlib` for Rust linkage.

## Verification and installation

- Verify each artifact's dynamic dependencies with the platform's tools. Artifacts must have no dynamic dependencies on compiler or language runtimes that require separate installation. Link those runtimes statically. Platform system libraries are allowed. For Windows MSVC, build with static CRT linkage and verify that PE imports contain no dynamic MSVC or UCRT dependencies.
- Install each plugin under the agent's `extensions/<plugin-id>/`. Set `package.json`'s `name` to the plugin ID. Place the selected artifact beside the manifest by default and use a relative path.
- For a dynamic library, use `"pi": { "extensions": ["./libpi_ext_ask_user_question.dylib"] }` with the filename for the target platform. For a standalone executable, use `"pi": { "native": [{ "command": "./pi-ext-ask-user-question" }] }` and include `.exe` on Windows. Preserve configured arguments and enabled state when replacing an installed plugin.
