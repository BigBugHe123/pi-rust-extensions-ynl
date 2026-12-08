# 插件编译约定

- `workflows` 默认编译为独立可执行文件，命名为 `pi-ext-workflows`。Windows 上的文件名加 `.exe`。
- 其他插件默认编译为带 C ABI 导出的动态库（`cdylib`）。用户明确指定产物类型时，按其要求构建。
- 默认独立构建，每个插件各自产出一个动态库或可执行文件。只有用户明确要求编译成合集时，才将指定插件合并为一个产物。合集的产物类型遵循上述约定。

## 安装版文案汉化

- 所有插件面向用户的简体中文文案都用自然、好懂的中文。这条要求适用于界面、命令和工具说明、参数和选项描述、补全提示、运行提示、错误消息和安装清单中的插件简介。
- 界面和运行提示直接说清楚能做什么、正在做什么、结果怎样，或接下来该怎么操作。错误提示先说清楚遇到了什么问题，知道怎么解决时，再说明该怎么做。按中文习惯处理语序、量词和复数，并检查带变量的提示实际显示出来是否通顺。
- 命令和工具说明直接说用途，例如「查看会话记忆状态」。参数说明说清楚要填什么和它控制什么。原文给出单位、默认值、可选值或留空行为时，要保留这些信息。例如将 `Maximum number of results to return` 译为「最多返回多少条结果」。
- 以 `observational-memory` 为例，`Observational Memory` 的界面标题译为「会话记忆」，`observer running on …` 的进度提示译为「正在整理刚才的对话，提取要点……」，`2 observations recorded` 的结果提示译为「已记下 2 条要点。」条数按实际结果填入。
- 编译安装插件时，将插件注册的展示文案临时译为简体中文，包括 `command` 说明、已注册方法和工具的描述、显示标签、参数说明、补全提示和其他面向用户的文本。翻译限于文案字段，命令名、方法名、工具名、参数键和枚举值沿用原值。
- 运行时交互 UI 的完整汉化是每个插件的安装前置条件。构建安装版前，逐个插件检查其交互入口和文案，包括面板、菜单、弹窗和确认框的标题、正文、按钮和选项，以及输入提示、校验错误、操作反馈和通知。将插件自带且面向用户显示的文案全部译为简体中文。选项有独立的内部值时，只翻译显示文字。
- 优先在临时源码副本中汉化并构建。编译和安装成功后，清理临时翻译文件、脚本和源码副本即完成本地安装。若直接修改了工作区，按下节规则只撤销本次汉化和构建引入的源码改动。保留已构建和安装的中文版产物。

## 临时生成项目文件与清理（所有构建方式）

- 编译所需的项目文件不存在时，在构建前按需动态生成。例如，独立可执行插件缺少 `src/main.rs` 时生成入口文件，缺少二进制目标配置时临时补充 `Cargo.toml`，需要包装项目时临时生成它的 `Cargo.toml`、`src/main.rs` 或 `src/lib.rs`。
- 构建结束后，无论成功或失败，都删除本次在项目文件夹动态生成的 `Cargo.toml`、`src/main.rs` 以及其他临时文件和目录。但是编译输出目录不管。
- 如果本次构建临时修改了原有 `Cargo.toml` 或其他项目文件，结束后只撤销本次构建引入的改动，保留构建前已有的文件和用户改动。

## 产物命名

插件 ID 使用 `extensions/` 下的目录名。Cargo 包名和独立可执行文件名保留连字符，动态库文件名将连字符转换为下划线。以 `extensions/ask-user-question/` 为例：

| 目标平台 | 动态库 | 独立可执行文件 |
| --- | --- | --- |
| macOS | `pi_ext_ask_user_question.dylib` | `pi-ext-ask-user-question` |
| Linux | `pi_ext_ask_user_question.so` | `pi-ext-ask-user-question` |
| Windows | `pi_ext_ask_user_question.dll` | `pi-ext-ask-user-question.exe` |

该插件的 Cargo 包名是 `pi-ext-ask-user-question`。现有可执行合集的文件名是 `pi-rust-ext`，Windows 下是 `pi-rust-ext.exe`。如果用户明确要求自定义合集且未指定名称，沿用 `pi-rust-ext` 作为产物基名，并按上表的平台规则生成文件名，例如 macOS 动态库为 `pi_rust_ext.dylib`。

## 构建方式

从 `pi-rust-extensions/` 工作区根目录执行。默认 Release 产物位于 `target/release/`，使用 `--target <目标三元组>` 时位于 `target/<目标三元组>/release/`，自定义 Cargo 输出目录时以实际配置为准。

- 独立动态库使用 `cargo build --release --locked -p pi-ext-todo --lib --features abi`。当前工作区需要显式开启 `abi`。只为本次要输出动态库的插件开启该特性，作为 Rust 依赖链接的插件使用 `rlib`。
- 独立可执行文件复用插件已有的 `src/main.rs` 和二进制目标。如果缺少入口，临时生成 `src/main.rs` 以调用插件库入口，例如 `fn main() -> std::process::ExitCode { pi_ext_todo::main() }`，并按需临时配置同名二进制目标。入口就绪后执行 `cargo build --release --locked -p pi-ext-todo --bin pi-ext-todo`。
- 构建 `workflows` 的默认产物时，按上述规则准备入口。缺少 `src/main.rs` 时，生成调用 `pi_ext_workflows::main()` 的临时入口。随后执行 `cargo build --release --locked -p pi-ext-workflows --bin pi-ext-workflows`，构建结束后按临时文件清理规则处理。
- 用户要求构建全部插件时，按各插件的默认产物类型构建，选用相同构建方式的插件可以使用多个 `-p` 参数批量构建。每个插件仍须产出独立文件，ABI 特性会因插件间依赖而传播时分开构建。
- 用户要求现有可执行合集时，执行 `cargo build --release --locked -p pi-rust-ext`。用户指定合集成员或要求动态库合集时，按需使用临时包装项目和统一入口，只链接指定插件。合集构建与各插件开启 `abi` 的构建分开执行，由合集入口负责导出所需的 C ABI 或提供可执行入口。

## 发布产物校验

- 检查产物文件名、目标系统和架构，并用目标平台工具检查动态依赖。发布产物应静态链接原本需要单独安装的编译器或语言运行时。Windows MSVC 构建使用静态 CRT，并检查 PE 导入项是否仍依赖动态 MSVC 或 UCRT。

## 安装清单

安装独立插件时，将产物默认放在代理目录的 `extensions/<插件 ID>/` 下，与 `package.json` 同目录。清单的 `name` 使用插件 ID，顶层 `description` 参考 `marketplace.json`，用简洁的中文介绍插件能做什么。例如，`observational-memory` 可写成「整理对话里的要点，方便后续继续处理任务，也可以回查这些要点。」按目标平台填写产物相对路径，并在替换已安装插件时保留现有参数和启用状态。

- 动态库在 `pi.extensions` 中登记，例如 `{"name":"ask-user-question","description":"向用户发起结构化问卷。","pi":{"extensions":["./pi_ext_ask_user_question.dylib"]}}`。
- 可执行文件在 `pi.native` 中登记，例如 `{"name":"workflows","description":"编排和执行多步骤工作流。","pi":{"native":[{"command":"./pi-ext-workflows"}]}}`。Windows 路径包含 `.exe`。
