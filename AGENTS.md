# Plugin build instructions

## Artifact selection

- For build or install requests with no format specified, build a dynamic library using the C ABI. Use executable artifacts when the user explicitly requests that format.
- Produce one artifact per requested plugin in the selected format. For an explicit request to build all plugins, use the plugins listed in `marketplace.json`. Build a combined artifact only when the user explicitly asks for a single shared library or executable.

Prefer adding dynamic library support to the existing plugin package. From the workspace root, select the output using the build command. Both commands below build the same `pi-ext-todo` package.

| Output | Command |
| --- | --- |
| Dynamic library | `cargo build --release --locked -p pi-ext-todo` |
| Standalone executable | `cargo build --release --locked -p pi-ext-todo --no-default-features --features standalone --bin pi-ext-todo` |

From a plugin directory, `cargo build --release --locked` uses the default dynamic library configuration. Build independent plugins together to share dependency compilation. Build a plugin that links another plugin separately from that dependency, so Cargo keeps the dependency's ABI feature off. For example, build `pi-ext-plan-mode` separately from `pi-ext-ask-user-question`. Keep the `rlib` crate type and Cargo's build cache so standalone and combined executables can link the same Rust library without compiling the plugin source again as binary source. Install only the requested plugin artifact.

## Shared plugin code

Reuse the plugin's existing initializer, tools, commands, events, and widgets. If configuration loading is part of the executable entry point, extract it into a shared initializer such as `fn configured_extension(agent_dir: &Path, cwd: &Path) -> pi_ext_sdk::Extension`. The dynamic library receives these paths from the host. The executable resolves them from its process. Use [todo's initialization](extensions/todo/src/lib.rs#L144) as an example.

## Dynamic library

Keep FFI in the separate `pi-ext-abi` crate. Its SDK dispatcher interface lives in `pi_ext_sdk::in_process`. In a plugin that defaults to a dynamic library, enable `pi-ext-abi` through the default `abi` feature and retain `rlib` for the normal Rust linkage used by executables and tests.

If the plugin inherits the workspace's `unsafe_code = "forbid"` through `[lints] workspace = true`, use `[lints.rust]` with `unsafe_code = "deny"` so the export macro can locally allow its generated C ABI functions.

```toml
[lib]
crate-type = ["cdylib", "rlib"]

[features]
default = ["abi"]
abi = ["dep:pi-ext-abi"]
standalone = []

[dependencies]
pi-ext-abi = { path = "../../crates/pi-ext-abi", optional = true }
pi-ext-sdk = { path = "../../crates/pi-ext-sdk" }

[lints.rust]
unsafe_code = "deny"
```

Export the C ABI entry points in `src/lib.rs` with the shared initializer.

```rust
#[cfg(feature = "abi")]
pi_ext_abi::export_extension!(configured_extension);
```

Deliver `libpi_ext_<name>.so` on Linux, `libpi_ext_<name>.dylib` on macOS, and `pi_ext_<name>.dll` on Windows, using underscores in the Cargo library name.

For extensions with process-only runner commands, use `Host::extension_runner()` for the library's child command and expose the handler with `pi_ext_abi::export_runner!`. This keeps the runner in the same plugin artifact. See `background-tasks`, `subagents`, and `workflows`.

## Standalone executable

Keep a public `main() -> std::process::ExitCode` in the plugin library. Resolve the agent directory with `pi_ext_sdk::paths::agent_dir()` and the working directory with `std::env::current_dir()`, then call `configured_extension(&agent_dir, &cwd).run()`. Keep existing calls from `pi-rust-ext <name>` working.

For a plugin that defaults to a dynamic library, declare its binary target with `required-features = ["standalone"]`. For `todo`, the binary calls the library's `main` entry point.

```toml
[[bin]]
name = "pi-ext-todo"
path = "src/main.rs"
required-features = ["standalone"]
```

```rust
fn main() -> std::process::ExitCode {
    pi_ext_todo::main()
}
```

Use `--no-default-features --features standalone` for the SDK-only executable. Set `default-features = false` when `pi-rust-ext` or another plugin links this plugin as a Rust library.

## Installation

- Install each plugin package under the agent's `extensions` directory. By default, put the artifact beside `package.json`. Use `"pi": { "extensions": ["./libpi_ext_todo.so"] }` for a Linux dynamic library or `"pi": { "native": [{ "command": "./pi-ext-todo" }] }` for a standalone executable. Include the subdirectory in the path when the artifact lives in a package subdirectory. Retain configured arguments and enabled state when replacing an installed plugin.
- On Windows MSVC, keep static CRT linkage enabled via `.cargo/config.toml`. Inspect the PE imports of each delivered DLL or executable and verify that it has no dynamic MSVC or UCRT dependency, including `VCRUNTIME*.dll`, `MSVCP*.dll`, `ucrtbase.dll`, and `api-ms-win-crt-*.dll`.
