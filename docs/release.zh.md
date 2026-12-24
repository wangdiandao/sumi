# 版本与发布

[English](release.md) | 中文

<a id="version-policy"></a>

## 版本号规则

Workspace 内全部 crate 统一使用根清单 `[workspace.package]` 的语义化版本号。Sumi 不使用抽象的 Phase 划分开发顺序，所有里程碑直接以实际版本号定义：

1. **`0.0.x` — 首次公开发布前的里程碑（`0.0.1`—`0.0.6`）**
   - 每完成一个里程碑递增 `patch`。
   - 内部接口、设置结构与文件合同允许自由演进；不面向终端用户发布正式安装包。
2. **`0.1.0` — 首个公开发布**
   - 在 Windows、macOS、Linux 上通过[发布门槛](design/product.zh.md#release-gates)，锁定设置存储与迁移、文件级元数据与容器格式的向前兼容承诺。
3. **`0.y.z`（`0.1.0 <= v < 1.0.0`）— 公开迭代期**
   - 递增 `minor`（`y`，`z` 归零）：新的功能里程碑、规格版本变更，或设置存储 / 文件合同的破坏性变更。
   - 递增 `patch`（`z`）：向后兼容的缺陷修复、平台适配修正、依赖安全更新与体验微调。
   - 同一版本混合多种变更时采用最高适用级别；所有破坏性变更必须在 [CHANGELOG.md](../CHANGELOG.md) 中写明迁移步骤。
4. **`1.0.0+` — 稳定期（严格遵循 [SemVer 2.0.0](https://semver.org/lang/zh-CN/)）**
   - `major`：设置存储、文件级元数据或其他公开合同的不兼容变更。
   - `minor`：向后兼容的新功能与公开弃用。
   - `patch`：向后兼容的缺陷修复与安全补丁。

规格本身的变更（默认值、可见行为、时序、布局、格式）按[设计闭合与发布判定](design/product.zh.md#design-closure-release-decision)执行：先更新规格文档，再随版本交付，不在实现中隐式改变。

<a id="versioned-roadmap"></a>

## 按版本号驱动的开发路线

| 目标版本 | 里程碑主题 | 交付范围 | 验收标准 |
| --- | --- | --- | --- |
| **`0.0.1`** | 工程骨架与无头文档内核 | 建立 Cargo Workspace、`rust-toolchain.toml`、CI 与依赖方向守护；落地 `sumi-text`（编码、换行、字素）、`sumi-syntax`（方言解析、增量重解析、保真序列化）、`sumi-document`（文档记录、事务、撤销历史、基础块编辑命令）与 `sumi-config` 默认设置 | 无头通过文档与语法矩阵（D 系列）、普通输入与结构向量、文件字节与兼容向量 |
| **`0.0.2`** | 即时预览编辑与应用壳层 | `sumi-editor` 即时预览（块视图、内联装饰、标记展开、选择、IME）与源代码模式；`sumi-app` 窗口壳层（经典 / 一体化样式、菜单栏、状态栏、单实例）、新建 / 打开 / 保存 / 另存为、最近文件；`sumi-theme` 与清简、墨夜主题；`zh-CN` / `en-US` 界面 | 三个平台均可新建、打开、编辑并保存 Markdown；编辑选择历史矩阵（E 系列）与系统输入法真机检查通过 |
| **`0.0.3`** | 工作区与数据安全 | 侧栏文件树 / 文件列表 / 大纲、文档查找替换、快速打开、工作区全文搜索、文件操作与监视、自动保存、草稿备份与恢复、外部修改、多窗口同文档同步、TextBundle / TextPack | 搜索文件恢复矩阵（F 系列）与故障注入测试通过 |
| **`0.0.4`** | 富内容 | 表格编辑、代码块（高亮、自动缩进）、数学公式（RaTeX + 编号 / 引用 / 宏）、图表（merman、`flow`、`sequence`）、HTML 安全子集与嵌入占位、图片插入 / 复制 / 移动 / 上传、剪贴板与拖放、脚注 / 目录 / 提示块 | 渲染异步竞态矩阵（R 系列）、表格派生内容资源矩阵（B 系列）与数学图表向量通过 |
| **`0.0.5`** | 导出、设置与主题完整度 | HTML / PDF / 图像导出与打印、Pandoc 导入导出、自定义命令；五套内置主题与用户覆盖；完整偏好设置与文件设置窗口、自定义快捷键、拼写检查、专注 / 打字机 / 只读 / 缩放、非 Markdown 文件预览 | 导出打印矩阵（X 系列）与导出向量通过 |
| **`0.0.6`** | 发布准备 | 欢迎页、更新检查（GitHub Releases）、随包帮助文档、三平台安装包与文件关联、可访问性、规格要求的界面语言、性能调优至门槛 | 界面时序安全可访问性矩阵（U 系列）、时序与界面布局向量、性能门槛通过 |
| **`0.1.0`** | **首个公开发布** | 在 Windows、macOS、Linux 上完成全部发布门槛，锁定设置存储与文件合同的向前兼容承诺 | [发布门槛](design/product.zh.md#release-gates)全部满足 |

<a id="changelog"></a>

## 变更日志

面向用户的变更在 PR 合并时记入 [CHANGELOG.md](../CHANGELOG.md) 的 `Unreleased`，包括新功能、可感知修复、安全与性能改进、平台要求变化以及设置 / 文件格式迁移说明。纯文档、仓库流程、仅 CI 调整或无外部影响的内部重构不写入变更日志。条目按模块分组：`Editing`、`Rendering`、`Files & Workspace`、`Export`、`UI & Themes`、`Platform & Packaging`、`Breaking & Migration`。

准备发版时：

1. 对照上一个发布 tag 至今的全部提交核对 `Unreleased`。
2. 将本次变更移至 `## X.Y.Z - YYYY-MM-DD` 标题下，并在顶部保留空的 `## Unreleased` 节。
3. 发布 GitHub Release 时，以该版本节作为发布正文（应用内更新窗口显示同一份说明），并附 `Full Changelog` 对比链接。

<a id="installer-packaging"></a>

## 安装包方案

| 平台 | 格式 | 产物命名 | 要点 |
| --- | --- | --- | --- |
| Windows | NSIS 3.x 安装程序 | `Sumi-<version>-windows-<arch>-setup.exe` | 安装目录含卸载程序与 `resources`；可选关联 Markdown 文件与加入 `PATH`；支持 `/S` 静默安装供应用内更新使用；卸载不删除用户文档与用户数据目录 |
| macOS | `.app` 应用包置于 DMG | `Sumi-<version>-macos-<arch>.dmg` | 声明 Markdown 文档类型；`open -a Sumi 文件.md` 启动 |
| Linux | AppImage 与 `.deb` | `Sumi-<version>-linux-<arch>.AppImage` / `sumi_<version>_<arch>.deb` | 桌面文件与 MIME 关联；命令行直接调用可执行名 |

- 每次发布附带同名 `.sha256` 与 `SHA256SUMS.txt`；应用内更新器按上表命名发现产物并在安装前校验 SHA-256（[A13](architecture.zh.md#a13)）。
- 安装包包含正文编辑、五套内置主题及其字体、离线代码高亮 / 公式 / 图表能力、英文拼写词典与帮助文档；Pandoc 不随包分发。
- 代码签名与公证在 `0.1.0` 发布流程中确定。

<a id="packaging-layout"></a>

### 打包输入与流水线

- **架构标签**：`<arch>` 在 Windows 与 macOS 为 `x64` / `arm64`，AppImage 为 `x86_64` / `aarch64`，`.deb` 为 Debian 架构名 `amd64` / `arm64`；`<version>` 取自 `[workspace.package].version`。`.deb` 控制文件中的 SemVer 预发布版本写作 `~`（`0.2.0~beta.1`），使其排在正式版之前；文件名仍使用 SemVer 版本。
- **输入文件**：NSIS 脚本、macOS `Info.plist`，以及 Linux 桌面文件、图标、`AppRun` 与 `.deb` 控制模板位于 `packaging/{windows,macos,linux}/`。主题、字体、英文词典与帮助文档已编译进可执行文件，因此安装包只包含一个可执行文件和许可声明（Sumi、内置字体、词典）：Windows 位于 `resources\licenses`，macOS 位于 `Contents/Resources/licenses`，Linux 位于 `/usr/share/doc/sumi`。
- **本地构建**：`cargo run -p xtask -- dist [--target <triple>] [--out <dir>]` 构建发布版可执行文件与当前平台的安装包，并为每个产物写入 `.sha256`，为输出目录（默认 `target/dist`）中的全部产物写入 `SHA256SUMS.txt`。Windows 需要 `makensis`（NSIS 3.x，或 `MAKENSIS` 变量），macOS 需要 `hdiutil`，Linux 需要 `appimagetool`（或 `APPIMAGETOOL`）、`dpkg-deb` 与 `dpkg-shlibdeps`。
- **Windows 安装程序**：按当前用户安装、无需提权，默认目录 `%LOCALAPPDATA%\Programs\Sumi`（可在目录页修改）并记住该目录，应用内更新器以 `/S` 运行时升级同一安装并沿用之前的组件选择。可选组件“关联 Markdown 文件”在 `HKCU\Software\Classes` 下登记 `md`、`markdown`、`mmd`、`mkd`、`mdwn`、`mdown`、`mdx`、`mdtxt`、`mdtext`、`rmd`、`rmarkdown`、`qmd`（Sumi 出现在“打开方式”中，仅对用户尚无处理程序的扩展名设为默认；不占用通用文本扩展名）；“添加到 PATH”修改用户 `PATH`。卸载程序只移除安装程序写入的内容。
- **macOS 应用包**：`Sumi.app`（可执行文件 `sumi`）声明 `net.daringfireball.markdown`（导入类型，扩展名同上）、TextBundle / TextPack 与纯文本为可编辑文档类型；签名确定前应用包使用临时（ad-hoc）签名。
- **Linux 包**：桌面文件声明 `text/markdown` 与 `text/x-markdown`；`.deb` 安装 `/usr/bin/sumi`，依赖由 `dpkg-shlibdeps` 计算并补充 GPUI 运行时加载的库。
- **发布流水线**：`.github/workflows/release.yml` 以同一 `xtask dist` 构建 `x86_64-pc-windows-msvc`、`aarch64-apple-darwin`、`x86_64-apple-darwin` 与 `x86_64-unknown-linux-gnu`，校验标签等于 `v<version>`，汇总 `SHA256SUMS.txt`，并在 `vX.Y.Z` 标签上以 `CHANGELOG.md` 中该版本小节为说明创建 GitHub Release。手动运行（`workflow_dispatch`）只把产物上传到该次工作流运行，从不发布。

<a id="prepare-and-publish"></a>

## 准备与发布

1. **发布 PR**：更新 `[workspace.package].version` 与内部依赖版本、刷新 `Cargo.lock`、整理 `CHANGELOG.md` 并同步文档中的版本说明。
2. **CI 与真机检查**：确认 `main` 上三个平台的 CI 全部通过（格式化、Clippy、Rustdoc、无头测试、规格向量、`gpui_kit::test` 界面测试），并完成发布门槛要求的真机检查与性能测量，结果记录在发布 PR 中。
3. **打标与分发**：在 `main` 上创建带附注的 `vX.Y.Z` tag，由发布流水线构建三个平台的安装包与校验文件，并附加到对应 GitHub Release。
