# Plugin build instructions

## Runtime linkage

- On every platform, build plugin shared libraries and executables without dynamic dependencies on compiler or language runtime libraries that must be installed separately. Link those runtimes statically when needed. Platform-provided system libraries and the plugin host's ABI are permitted.
- Inspect each built plugin artifact's dynamic dependencies with the target platform's tools and verify this requirement before considering the build complete.
- On Windows MSVC, keep static CRT linkage enabled via `.cargo/config.toml`. Inspect PE imports for dynamic MSVC or UCRT dependencies, including `VCRUNTIME*.dll`, `MSVCP*.dll`, `ucrtbase.dll`, and `api-ms-win-crt-*.dll`.

## Artifact selection

- For build or install requests with no format specified, build a dynamic library using the C ABI. Use executable artifacts when the user explicitly requests that format.
- Produce one artifact per requested plugin in the selected format. For an explicit request to build all plugins, use the plugins listed in `marketplace.json`. Build a combined artifact only when the user explicitly asks for a single shared library or executable.

## Shared plugin code

Reuse the plugin's existing initializer, tools, commands, events, and widgets. If configuration loading is part of the executable entry point, extract it into a shared initializer such as `fn configured_extension(agent_dir: &Path, cwd: &Path) -> pi_ext_sdk::Extension`. The dynamic library receives these paths from the host. The executable resolves them from its process. Use [todo's initialization](extensions/todo/src/lib.rs#L144) as an example.

## Dynamic library

From the workspace root, run `cargo build --release --locked -p pi-ext-todo`, substituting the requested package name. From that plugin's directory, run `cargo build --release --locked`.

Build independent plugins together to share dependency compilation. Build `plan-mode` separately from `ask-user-question` and `compactor` separately from `goal` and `background-tasks` to keep the dependencies' ABI features disabled. Temporarily enable Rust linkage for those dependencies as described below.

Keep FFI in the separate `pi-ext-abi` crate. Its SDK dispatcher interface lives in `pi_ext_sdk::in_process`. The default `abi` feature enables the optional `pi-ext-abi` dependency and the C ABI exports. The empty `standalone` feature is a switch for the temporary executable target and for tests that require it.

If the plugin inherits the workspace's `unsafe_code = "forbid"` through `[lints] workspace = true`, use `[lints.rust]` with `unsafe_code = "deny"` so the export macro can locally allow its generated C ABI functions.

```toml
[lib]
crate-type = ["cdylib"]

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

## Temporary Rust linkage

A plugin manifest normally declares `crate-type = ["cdylib"]`. Before a build or test that links a plugin as a Rust crate, temporarily set `crate-type = ["cdylib", "rlib"]` in the manifests listed below.

| Build or test | Manifests to change |
| --- | --- |
| Standalone executable | The requested plugin and any plugin dependencies it links |
| Combined `pi-rust-ext` executable | All plugins listed in `crates/pi-rust-ext/Cargo.toml` |
| Integration test that imports a plugin crate | The imported plugin and any plugin dependencies it links |
| `plan-mode` dynamic library | `ask-user-question` |
| `compactor` dynamic library | `goal` and `background-tasks` |

Keep `default-features = false` on plugin dependencies so their ABI exports stay disabled when linked into another crate.

## Standalone executable

Keep a public `main() -> std::process::ExitCode` in the plugin library. Resolve the agent directory with `pi_ext_sdk::paths::agent_dir()` and the working directory with `std::env::current_dir()`, then call `configured_extension(&agent_dir, &cwd).run()`. Keep existing calls from `pi-rust-ext <name>` working.

When a user requests a standalone executable, temporarily add the following target to the requested plugin's manifest and generate its `src/main.rs`. Use the plugin package name for the target and its Rust crate name in the generated entry point. For example, for `todo`:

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

From the workspace root, build the executable with:

```sh
cargo build --release --locked -p pi-ext-todo --no-default-features --features standalone --bin pi-ext-todo
```

## Cleanup

After each build or test attempt, including on failure:

1. Delete any generated plugin `src/main.rs`.
2. Remove any temporary `[[bin]]` block from the plugin's `Cargo.toml`.
3. Remove temporary `rlib` entries and verify that every affected plugin manifest is back to `crate-type = ["cdylib"]`.

## Installation

- Install only the requested plugin artifact. Install each plugin package under the agent's `extensions` directory. By default, put the artifact beside `package.json`. Use `"pi": { "extensions": ["./libpi_ext_todo.so"] }` for a Linux dynamic library or `"pi": { "native": [{ "command": "./pi-ext-todo" }] }` for a standalone executable. Include the subdirectory in the path when the artifact lives in a package subdirectory. Retain configured arguments and enabled state when replacing an installed plugin.
<<<<<<< HEAD
=======
- On Windows MSVC, keep static CRT linkage enabled via `.cargo/config.toml`. Inspect the PE imports of each delivered DLL or executable and verify that it has no dynamic MSVC or UCRT dependency, including `VCRUNTIME*.dll`, `MSVCP*.dll`, `ucrtbase.dll`, and `api-ms-win-crt-*.dll`.
>>>>>>> d417ee9bec9ea8ed17b71fe4a82f8339b6de9e87
