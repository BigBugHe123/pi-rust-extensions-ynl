<p align="center">
  <img alt="pi-rust-extensions banner" src="docs/assets/pi-rust-extensions-banner.svg" width="100%">
</p>

# pi-rust-extensions

Extensions for [pi-rust](https://github.com/yannelli/pi-rust), written in Rust.

Marketplace releases bundle the extensions into one binary, `pi-rust-ext`. Each release attaches the binary for each supported target, a signed `index.json`, and its signature. pi-rust checks the Ed25519 signature of the index and the SHA-256 of each download before it installs an extension.

## Install an extension

```sh
pi install marketplace:<name>
```

For example, `pi install marketplace:todo`. You can also open `/extensions` in the pi TUI to browse, install, and remove extensions.

## Extensions

### Agents and workflow

| Extension | Description |
| --- | --- |
| [`subagents`](extensions/subagents/README.md) | Delegate tasks to child pi agents (explore, build, advisor, custom) in the foreground, background, or in parallel. |
| [`todo`](extensions/todo/README.md) | Phased todo plans with dependencies, per-subagent scopes, a widget above the editor, and `/todos`. |
| [`goal`](extensions/goal/README.md) | Persistent goals, task trees, autonomous continuation, and completion audits. |
| [`workflows`](extensions/workflows/README.md) | Fixed and dynamic multi-agent workflows with per-step models, tools, skills, MCP servers, subagent rules, and env; waits, loops, goals, and approvals that wait for you; background runs that outlive pi; a TUI editor (`/workflows`), the `workflow` tool, and authoring skills. |
| [`simple-goal`](extensions/simple-goal/README.md) | One objective that keeps the agent working until a configurable evaluator agrees it is done. |
| [`plan-mode`](extensions/plan-mode/README.md) | Codex-like read-only `/plan` mode: explore, ask structured questions, and approve a complete plan before pi edits files. |
| [`ask-user-question`](extensions/ask-user-question/README.md) | Tabbed questionnaire tool (`ask_user_question`) for structured answers from the user. |
| [`background-tasks`](extensions/background-tasks/README.md) | Durable background shell jobs with output and task management. |
| [`timers`](extensions/timers/README.md) | `sleep`, heartbeat watchdogs, and scheduled prompts that wake the agent. |
| [`rewind`](extensions/rewind/README.md) | Per-turn shadow git checkpoints and conversation restoration. |

### Context and memory

| Extension | Description |
| --- | --- |
| [`compactor`](extensions/compactor/README.md) | Zero-LLM structured compaction summaries or LLM summaries with an active-work header, plus session recall and context budget tools. |
| [`observational-memory`](extensions/observational-memory/README.md) | Records observations and reflections during a session, uses them as the compaction summary, and adds a recall tool. |
| [`context-include`](extensions/context-include/README.md) | Expand `@path.md` lines in `AGENTS.md` context files into an extra system prompt section. |
| [`tool-results`](extensions/tool-results/README.md) | Shrink tool results before the model reads them: terminal cleanup, JSON to TOON or tables, and large results stored behind `tool_result_get`, with per-tool rules and `/tool-results`. |
| [`deferred`](extensions/deferred/README.md) | Defer tools, MCP tools, skills, context files, and prompt sections, list them by name only, or disable them, with `deferred_search` to load them on demand. |

### Tools

| Extension | Description |
| --- | --- |
| [`web-search`](extensions/web-search/README.md) | Search the web and read URLs with model-native and search providers. |
| [`chrome`](extensions/chrome/README.md) | Control Chrome through the DevTools Protocol with session authorization. |
| [`computer-use`](extensions/computer-use/README.md) | Observe desktop windows and send keyboard and pointer input. |
| [`ssh`](extensions/ssh/README.md) | Reusable SSH profiles, shared connections, remote tools, and remote bash mode. |
| [`lens`](extensions/lens/README.md) | Post-write formatters, linters, type checks, LSP diagnostics for any file extension, and a read-before-edit guard. |
| [`typesafe`](extensions/typesafe/README.md) | Structured TypeSafe judgments with session controls and usage limits. |

### Providers

| Extension | Description |
| --- | --- |
| [`hybrid-router`](extensions/hybrid-router/README.md) | The `hybrid/auto` virtual model. The classifier of a local llama.cpp model sends simple prompts to the local model and the other prompts to a remote model. While the machine is busy, prompts go to the remote model. Set it up with `/hybrid`. |
| [`ollama`](extensions/ollama/README.md) | Discovers models from a local Ollama, registers the `ollama` provider, and manages models with `/ollama`. |
| [`subscription-router`](extensions/subscription-router/README.md) | Several ChatGPT Codex and Anthropic subscription accounts behind one provider, picked per request (manual, fill, threshold, or balance), with failover, Codex usage resets, fallback to other providers, and `router/<profile>` virtual models. |

### Claude Code and Codex

| Extension | Description |
| --- | --- |
| [`hooks`](extensions/hooks/README.md) | Run Claude Code and Codex hooks (PreToolUse, PostToolUse, Stop, and more) from pi, with per-hook trust. |
| [`claude-marketplace`](extensions/claude-marketplace/README.md) | Add Claude Code plugin marketplaces and install their commands, skills, agents, hooks, MCP servers, output styles, bin executables, and user config into pi. |
| [`permissions`](extensions/permissions/README.md) | Allow, ask, and deny rules for pi tool calls, loaded from Claude Code settings, Codex rules files, and pi's own rules, with `/permissions` to pick sources and scope. |

### Terminal

| Extension | Description |
| --- | --- |
| [`statusline`](extensions/statusline/README.md) | Configurable footer status line: builtin presets and themes, command scripts, Claude Code, Cursor, and Codex status lines, and the `/statusline` editor. |
| [`compact-tui`](extensions/compact-tui/README.md) | Compact animated rows for the built-in tools, a working indicator that names each step, a busy title, and a run summary. |
| [`iterm2`](extensions/iterm2/README.md) | iTerm2 integration: tab color follows the agent state with themes and per-state colors (`/iterm2`), session badge, status bar user variables, attention requests, and `/terminal-setup`. |

## Build an extension as a shared library

Build the selected plugin with the `abi` feature and load the resulting library
with a `pi-rust` host that supports the native C ABI:

```sh
cargo build --release --locked -p pi-ext-todo --lib --features abi
pi --extension ./target/release/libpi_ext_todo.dylib
```

Use `libpi_ext_todo.so` on Linux and `pi_ext_todo.dll` on Windows. The host and
extension must target the same OS and architecture. On Linux, use a dynamically
linked host and the same libc for both builds.

For a local install, place the library and its `package.json` under the host's
agent directory at `extensions/todo/`. The Extensions page in Paseo displays
the manifest's top-level `description` beneath the plugin name. Use the
extension's summary in `marketplace.json` when preparing a local manifest.
Marketplace installs copy this field into the manifest automatically. This
manifest names the macOS library.

```json
{
  "name": "todo",
  "description": "Organize tasks into phases with dependencies and show their progress.",
  "pi": {"extensions": ["./libpi_ext_todo.dylib"]}
}
```

Build the marketplace bundle with the default Cargo features. When building a
plugin with `abi`, its plugin dependencies should use their default features
so only the selected plugin exports the C entry points.

## Layout

| Path | Contents |
| --- | --- |
| `crates/pi-ext-sdk` | Rust SDK for the pi-rust native extension protocol |
| `crates/pi-ext-abi` | C ABI exports for shared-library extensions |
| `crates/pi-rust-ext` | The multi-call binary |
| `extensions/<name>` | One crate for each extension |
| `crates/marketplace-index` | Writes the release `index.json` |
| `crates/xtask` | Release tooling: `cargo xtask plan`, `prepare`, `notes`, and `check-tag` |
| `marketplace.json` | Catalog data for the release index |
| `scripts/verify-release.sh` | Checks the signature and archives of a release |

## Docs

See [docs/INDEX.md](docs/INDEX.md). [docs/release.md](docs/release.md) tells how to make and verify a release.
