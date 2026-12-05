# 开发指南

[English](development.md) | 中文

<a id="contribution-workflow-and-branch-naming"></a>

## 贡献流程与分支命名

- Issue 提议、范围合规与评审要求见[贡献指南](../CONTRIBUTING.zh.md)。
- 从最新 `main` 创建分支，使用小写英文与连字符 `<类型>/<简短主题>`（如 `feat/live-preview-enter`、`fix/crlf-roundtrip`、`docs/rendering-spec`），并在 PR 说明中关联对应 Issue。
- 前缀按改动目的选用：`feat/`、`fix/`、`docs/`、`test/`、`refactor/`、`perf/`、`ci/`、`chore/`、`release/`。

<a id="workspace-and-module-organization"></a>

## Workspace 与模块组织

Sumi 通过多 crate Workspace 强制单向依赖，完整拓扑与各 crate 职责见[系统架构](architecture.zh.md#workspace-module-layout)：

- **无头核心（`crates/sumi-{text,syntax,document,config,theme,render,persist,workspace,host,export,spell,net}`）**：承载文档模型、方言解析与序列化、编辑命令语义、派生渲染、持久化、工作区、设置、主题、导出、拼写与联网服务，零 GPUI 依赖。`sumi-host` 的平台实现隔离在 `src/platform/{windows,macos,linux}/`。
- **编辑表面（`crates/sumi-editor`）**：基于 GPUI Kit 的即时预览与源代码模式表面，只做输入路由与呈现，编辑语义调用 `sumi-document`。
- **桌面主程序（`crates/sumi-app`）**：`shell/` + `features/*` 垂直功能切片、命令注册表、多窗口同步枢纽与国际化资源。
- **仓库自动化（`xtask`）与打包（`packaging/`）**：`cargo run -p xtask -- deps` 守护依赖方向；`cargo run -p xtask -- dist` 以 `packaging/` 中的输入构建安装包（见[安装包方案](release.zh.md#packaging-layout)）。
- 根 `Cargo.toml` 统一声明 `[workspace.package]`、`[workspace.dependencies]` 与 `[workspace.lints]`；GPUI 栈只以 `gpui-kit` 一个依赖引入（见[技术栈锁定](architecture.zh.md#tech-stack)）。Workspace 依赖方向由自动化测试守护，任何 `sumi-editor` / `sumi-app` 以外的 crate 引入 GPUI 都视为失败。

<a id="coding-conventions"></a>

## 编码规范

- **规格先行**：从[文档索引](index.zh.md)定位当前规格。涉及产品行为、默认值、时序、布局、数据合同、架构或技术栈的变更，先在同一 PR 中同步更新中英双语文档（`*.md` 与 `*.zh.md`），再改实现。规格中的“必须 / 禁止 / 允许”不可由实现自行放宽。
- **设计适配需登记**：因技术栈无法原样实现的规格机制，只能通过[设计适配](architecture.zh.md#design-adaptations)表登记的 `A#` 处理，并在对应规格章节标注；不得在实现中隐式改变可观察行为。
- **守住模块边界**：
  - `sumi-editor` 与 `sumi-app` 以外的 crate 保持零 GPUI 依赖、可完全无头测试。
  - 同一功能只有一个业务入口；菜单、快捷键、工具栏、文件事件与自动任务只派发命令。
  - 所有文本修改经过事务；视图刷新中不得偷偷改写文本。
  - 每个功能切片独占自身的 GPUI `Entity`、输入状态与滚动句柄；根视图不堆积跨功能字段，不维护全局弹窗大枚举。
- **文本位置**：逻辑位置一律使用 Unicode 标量值偏移，光标移动与删除按扩展字素簇；与 GPUI / Rope 的 UTF-8 字节偏移之间必须显式转换，禁止混用。
- **异步任务**：任务必须携带文档身份、epoch、修订与取消令牌，完成时重新校验身份；取消必须幂等，终态后 1 秒内释放临时资源。
- **数据安全**：文件写入统一经过同目录临时文件 → `sync_all` → 原子替换；不可编码字符、截断与写入失败必须报错，不得伪成功。
- **界面控件**：优先使用 `gpui-component` 组件与主题 Token；确需自绘时基于 `gpui-base` 的行为与无障碍设施实现，不硬编码颜色与字号。
- **国际化**：所有用户可见文案来自 `rust-i18n` 本地化资源，`zh-CN` 与 `en-US` 同步维护；不在代码中硬编码界面文字。
- **日志与隐私**：日志不得记录正文、凭据或剪贴板内容；外部命令只来自用户配置。
- **Rust 工程约定**：Rust 2024；收窄可见性（`pub(crate)` / `pub(super)`）；库边界使用 `thiserror` 定义领域错误，错误携带稳定错误码与本地化消息键；库代码禁止 `unwrap` / `expect`（测试除外）；优先静态分发与封闭枚举。

<a id="testing-conventions"></a>

## 测试规范

按需验证的行为选择最低有效测试层级：

| 层级 | 机制与位置 | 覆盖范围 |
| --- | --- | --- |
| 纯逻辑单元测试 | 各 crate 内的普通 `#[test]` | 文本偏移与字素、编码检测与编解码、方言解析与保真序列化、设置归一化与迁移、主题合并、缓存键与任务状态机 |
| 规格向量测试 | `crates/sumi-document/tests/vectors/` 等数据驱动测试，用例名包含向量 ID（如 `v01_…`、`t03_…`） | [确定性向量](design/acceptance.zh.md#deterministic-input-operation-result-vectors)中的文本、选择、撤销、文件字节、公式、图表与导出向量；时序向量使用受控时钟 |
| 验收矩阵映射 | 测试名或注释标注验收 ID（`D01`、`E07`、`R10` …） | [完整验收矩阵](design/acceptance.zh.md#complete-acceptance-matrix)每个 ID 至少对应一个自动化测试或记录在案的真机检查；修复缺陷时保留回归用例 |
| 无头 UI 集成测试 | `#[gpui_kit::test]` 与 `gpui_kit::test`（启用 `gpui-kit/test-support`） | 编辑表面、标记展开、覆盖层层级、焦点循环、菜单与快捷键、响应式断点、布局向量 |
| 故障注入测试 | 注入写入失败、磁盘变化、进程中断与窗口同步乱序 | 保存、自动保存、草稿备份与恢复、外部修改、多窗口同步（发布门槛要求） |
| 性能基准 | 发布构建 + 固定文档与主题，`cargo bench` / 专用计时工具 | [性能验收环境](design/quality.zh.md#performance-acceptance-environment)中的全部指标，按平台分别记录 |
| 真机验证 | 手工或 `agent-desktop` 驱动真实窗口 | 系统输入法、原生文件对话框、打印、字体栅格化、文件关联与单实例转交、真实屏幕延迟 |

测试编写约定：

- 不依赖 GPUI `App` / `Window` 时优先使用普通 `#[test]`。
- 使用确定性执行器与受控时钟验证调度周期、防抖、超时与取消；不以真实 `sleep` 断言时序。
- 每个断言同时覆盖适用的文本、节点模型、选择、历史、dirty、可视结果与持久化副作用；截图相似或“文件存在”不算成功。
- 验证结果（平台、版本、文档、操作序列与结果）记录在对应 Issue 或 PR 中，不提交过程日志或截图。

<a id="upstream-contributions"></a>

## 上游贡献

- 确认 GPUI Kit（`gpui-base`、`gpui-component`）、GPUI（Zed）、RaTeX、merman、`krilla`、`spellbook`、`pulldown-cmark` 等上游存在缺陷时，先基于当前锁定版本构造最小复现。
- 遵循对应上游仓库的贡献、测试与许可规则，围绕单一问题提交最小可验证补丁。
- 在本地跟踪 Issue 中关联上游 Issue / PR，记录临时绕过方案及其移除条件；不使用长期 fork 或 `[patch]` 替代上游修复。

<a id="development-environment"></a>

## 开发环境

安装 [Rustup](https://rustup.rs/)，工具链由仓库根目录的 `rust-toolchain.toml` 锁定（Rust `1.100.0`，含 `clippy` 与 `rustfmt`）。

| 平台 | 状态 | 构建依赖 |
| --- | --- | --- |
| Windows 11 x64 | 目标平台 | Visual Studio Build Tools（“使用 C++ 的桌面开发”工作负载，含 MSVC x64 与 Windows SDK） |
| macOS（Apple Silicon / x64） | 目标平台 | Xcode 命令行工具 |
| Linux（Ubuntu 24.04 x64） | 目标平台 | 标准 C/Rust 工具链，以及 GPUI 所需的 Vulkan、Wayland / X11、xkbcommon、fontconfig 开发包 |

- 导出相关测试中的 Pandoc 格式需要本机安装 Pandoc ≥ 2.0；未安装时对应用例跳过并在结果中注明。
- 在并行 Git worktree 中开发时，将 `CARGO_TARGET_DIR` 指向主检出的 `target` 目录以复用增量构建缓存。

<a id="local-checks"></a>

## 本地检查

Cargo Workspace 自 `0.0.1` 起建立。提交或更新 PR 前，按改动范围运行检查：

```powershell
git diff --check origin/main
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
$env:RUSTDOCFLAGS = '-D warnings'; cargo doc --locked --workspace --no-deps --all-features
cargo test --locked --workspace --all-features
```

无头核心迭代期间的定向测试：

```powershell
cargo test --locked -p sumi-text -p sumi-syntax -p sumi-document
```
