# Plugin build instructions

- Build each plugin as its own executable. Each plugin under `extensions/<name>` must have a standalone `pi-ext-<name>` binary target whose entry point calls that plugin's library entry point.
- For a single plugin, run `cargo build --release --locked -p pi-ext-<name> --bin pi-ext-<name>` from this repository root. For all plugins, build the standalone binary targets listed by `marketplace.json`. A single Cargo invocation may build multiple targets.
- Use the standalone binaries for plugin build and deployment requests. Keep the shared `pi-rust-ext <name>` entry point available for existing callers.
- On Windows MSVC, keep static CRT linkage enabled via `.cargo/config.toml`. Inspect the PE imports of each Windows executable being delivered and verify it has no dynamic MSVC or UCRT dependency, including `VCRUNTIME*.dll`, `MSVCP*.dll`, `ucrtbase.dll`, and `api-ms-win-crt-*.dll`.
- When installing plugins locally, keep their packages under the agent's `extensions` directory. Point each manifest at its own standalone executable and retain its existing arguments and enabled state.
