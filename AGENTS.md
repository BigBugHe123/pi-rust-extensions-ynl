# 插件编译约定

- 默认将插件编译为带 C ABI 导出的动态库（`cdylib`）。除 `workflows` 外，只有用户明确要求可执行文件时，才编译为可执行文件。
- `workflows` 默认编译为独立可执行文件 `pi-ext-workflows`（Windows 上为 `pi-ext-workflows.exe`）。用户明确指定其他产物类型时，按其要求构建。
- 默认独立构建，每个插件各自产出一个动态库或可执行文件。只有用户明确要求编译成合集时，才将指定插件合并为一个产物。合集的产物类型仍遵循上一条。

## 临时生成项目文件与清理（所有构建方式）

- 编译所需的项目文件不存在时，在构建前按需动态生成。例如，独立可执行插件缺少 `src/main.rs` 时生成入口文件，缺少二进制目标配置时临时补充 `Cargo.toml`，需要包装项目时临时生成它的 `Cargo.toml`、`src/main.rs` 或 `src/lib.rs`。
- 构建结束后，无论成功或失败，都删除本次在项目文件夹动态生成的 `Cargo.toml`、`src/main.rs` 以及其他临时文件和目录。但是编译输出目录不管。
- 如果本次构建临时修改了原有 `Cargo.toml` 或其他项目文件，结束后只撤销本次构建引入的改动，保留构建前已有的文件和用户改动。

## 产物命名

插件 ID 使用 `extensions/` 下的目录名。Cargo 包名和独立可执行文件名保留连字符，动态库文件名将连字符转换为下划线。以 `extensions/ask-user-question/` 为例：

| 目标平台 | 动态库 | 独立可执行文件 |
| --- | --- | --- |
| macOS | `libpi_ext_ask_user_question.dylib` | `pi-ext-ask-user-question` |
| Linux | `libpi_ext_ask_user_question.so` | `pi-ext-ask-user-question` |
| Windows | `pi_ext_ask_user_question.dll` | `pi-ext-ask-user-question.exe` |

该插件的 Cargo 包名是 `pi-ext-ask-user-question`。现有可执行合集的文件名是 `pi-rust-ext`，Windows 下是 `pi-rust-ext.exe`。如果用户明确要求自定义合集且未指定名称，沿用 `pi-rust-ext` 作为产物基名，并按上表的平台规则生成文件名，例如 macOS 动态库为 `libpi_rust_ext.dylib`。

## 构建方式

从 `pi-rust-extensions/` 工作区根目录执行。默认 Release 产物位于 `target/release/`，使用 `--target <目标三元组>` 时位于 `target/<目标三元组>/release/`，自定义 Cargo 输出目录时以实际配置为准。

- 独立动态库使用 `cargo build --release --locked -p pi-ext-todo --lib --features abi`。当前工作区需要显式开启 `abi`。只为本次要输出动态库的插件开启该特性，作为 Rust 依赖链接的插件使用 `rlib`。
- 独立可执行文件复用插件已有的 `src/main.rs` 和二进制目标。如果缺少入口，临时生成 `src/main.rs` 以调用插件库入口，例如 `fn main() -> std::process::ExitCode { pi_ext_todo::main() }`，并按需临时配置同名二进制目标。入口就绪后执行 `cargo build --release --locked -p pi-ext-todo --bin pi-ext-todo`。
- 用户要求构建全部插件时，选择 `extensions/` 下的插件包，逐个构建或使用多个 `-p` 参数批量构建。每个插件仍须产出独立文件，ABI 特性会因插件间依赖而传播时分开构建。
- 用户要求现有可执行合集时，执行 `cargo build --release --locked -p pi-rust-ext`。用户指定合集成员或要求动态库合集时，按需使用临时包装项目和统一入口，只链接指定插件。合集构建与各插件开启 `abi` 的构建分开执行，由合集入口负责导出所需的 C ABI 或提供可执行入口。

## 产物校验

- 检查产物文件名、目标系统和架构，并用目标平台工具检查动态依赖。发布产物应静态链接原本需要单独安装的编译器或语言运行时。Windows MSVC 构建使用静态 CRT，并检查 PE 导入项是否仍依赖动态 MSVC 或 UCRT。

## 安装清单

安装独立插件时，将产物默认放在代理目录的 `extensions/<插件 ID>/` 下，与 `package.json` 同目录。清单的 `name` 使用插件 ID。按目标平台填写产物相对路径，并在替换已安装插件时保留现有参数和启用状态。

- 动态库在 `pi.extensions` 中登记，例如 `{"name":"ask-user-question","pi":{"extensions":["./libpi_ext_ask_user_question.dylib"]}}`。
- 可执行文件在 `pi.native` 中登记，例如 `{"name":"ask-user-question","pi":{"native":[{"command":"./pi-ext-ask-user-question"}]}}`。Windows 路径包含 `.exe`。
