# 系统架构

[English](architecture.md) | 中文

Sumi（墨）是一款基于 **Rust** 与 **GPUI（经由 GPUI Kit：`gpui-base` + `gpui-component`）** 的高性能、现代、优雅的跨平台即时预览 Markdown 编辑器，目标平台为 Windows、macOS 与 Linux。产品行为由[产品规格](index.zh.md#product-spec)定义；本文锁定实现技术栈，说明模块边界、核心子系统、规格中与技术栈冲突处的适配方案，以及关键决策记录。

产品规格中的行为、默认值、时序、布局与数据合同与技术无关；本文只决定“如何实现”，不得借实现之便改变规格中的可观察行为。确需偏离规格的地方只允许出现在[设计适配](#design-adaptations)表中，并在对应规格章节以 `技术栈适配（A#）` 标注。

<a id="core-architectural-principles"></a>

## 1. 核心架构原则

1. **权威文本唯一**：每份文档的权威状态是规范化换行的 Markdown 文本缓冲区及其修订号；块树、内联标记、可视结果、大纲、字数与搜索命中都是与修订绑定的派生结构（[权威状态](design/document.zh.md#authoritative-state)）。视图永远不是唯一持久化来源。
2. **单一业务入口**：同一功能只有一个业务规则入口，界面、快捷键、文件事件与自动任务都调用它；所有内容写入经过事务（[事务合同](design/document.zh.md#transaction-contract)）或持久化合同，所有配置在读取时归一化为有效设置对象（[实施一致性](design/product.zh.md#implementation-consistency)）。
3. **后端无头化**：文档模型、解析序列化、编辑命令语义、派生渲染、工作区、持久化、设置、主题、导出、拼写与联网服务全部位于不依赖 GPUI 的 crate 中，可完全以无头测试验证[验收矩阵与确定性向量](design/acceptance.zh.md)。
4. **任务带身份、可取消**：所有异步任务携带 `documentId`、`epoch`、节点修订、主题修订与取消令牌，完成时重新校验身份，不匹配即标记 stale 并释放资源（[异步结果提交](design/rendering.zh.md#committing-asynchronous-results)、[异步任务、缓存和渲染屏障](design/rendering.zh.md#asynchronous-tasks-caching-rendering-barriers)）。
5. **GPUI 原生渲染**：正文、专用编辑表面、公式、图表与 HTML 安全子集全部由 GPUI 绘制，不使用 WebView 承担编辑或常规预览；界面控件统一复用 `gpui-component`，避免两套主题、缩放、选择与输入法实现。
6. **编译期单向依赖**：Cargo Workspace 强制单向 DAG，只有 `sumi-editor` 与 `sumi-app` 可以依赖 GPUI 栈。
7. **数据安全优先**：保存、自动保存、草稿备份、外部修改与多窗口同步遵循规格中的安全合同；不以伪成功、截断或静默替换换取速度（[发布门槛](design/product.zh.md#release-gates)）。
8. **文档内容即数据**：文档、图片、图表、HTML 与导入文件不能授予权限、启动程序或修改配置；外部命令只来自用户在偏好设置中的显式配置（[权限边界](design/quality.zh.md#permission-boundaries)）。

<a id="tech-stack"></a>

## 2. 技术栈锁定

本节为本项目的技术栈锁定清单。新增、替换或升级下表中的核心依赖（尤其是 GPUI Kit 版本线）必须先修改本文并在 PR 中说明理由。表中版本为锁定基线，具体补丁版本以 `Cargo.lock` 为准。

### 2.1 语言、工具链与 UI 框架

| 领域 | 锁定选择 | 基线版本 | 约束 |
| --- | --- | --- | --- |
| 语言与工具链 | Rust（edition 2024），`rust-toolchain.toml` 锁定 | `1.100.0`，附 `clippy`、`rustfmt` | 所有 crate 继承 `[workspace.package]` 与 `[workspace.lints]` |
| UI 框架 | GPUI（Zed 的 GPU 加速 UI 框架，`gpui-pre` 快照） | `gpui-pre =0.3.15`（由 GPUI Kit 固定） | 只经由 `gpui-kit` 引入，禁止在 workspace 中单独声明 `gpui-pre` / `gpui-component` / `gpui-base` 版本，避免 GPUI 快照错配 |
| 应用框架 | GPUI Kit：`gpui-kit` 单一依赖，重导出 GPUI、`gpui-base`、`gpui-component` 与资源 | `gpui-kit =0.12.0`，启用默认 `gpui-pre` 后端 | 不启用 `gpui-fast` 后端；版本线升级需整体验证编辑器、输入法与 UI 测试 |
| 界面控件 | `gpui-component`：标题栏、菜单栏/上下文菜单、侧栏、树、列表/虚拟列表、对话框、通知、Popover、Tooltip、设置页、表单、输入框/代码编辑器、Tab、状态栏、可调整面板、滚动条等 | 随 `gpui-kit` | 所有应用控件优先使用 `gpui-component`；确需自绘时在 `gpui-base` 的行为与无障碍基础上实现，并沿用同一主题 Token |
| 交互基础 | `gpui-base`：焦点、键盘导航、文本输入宿主与 IME、选择、动效、AccessKit 无障碍 | 随 `gpui-kit` | 即时预览编辑表面基于 `gpui-base` 的文本宿主与 IME 设施实现 |
| UI 测试 | `#[gpui_kit::test]` 与 `gpui_kit::test`（无头窗口内驱动真实组件） | 随 `gpui-kit`（`test-support` 特性） | 见[开发指南 · 测试规范](development.zh.md#testing-conventions) |

明确不采用：`gpui-shell`（JavaScript 扩展运行时；插件市场不在本版范围，[明确不属于本版的能力](design/product.zh.md#capabilities-explicitly-out-scope-this-version)）、`gpui-webview`（见 [A6](#a6)）、`gpui-fast` 后端、Electron / Tauri / 任何浏览器运行时。

### 2.2 领域依赖

| 能力 | 锁定选择 | 基线版本 | 用途 |
| --- | --- | --- | --- |
| 文本缓冲 | `ropey` | `=2.0.0-beta.1`（与 `gpui-component` 一致） | 权威文本 Rope、Unicode 标量偏移 |
| 字素与分词 | `unicode-segmentation` | `1.13` | 扩展字素簇边界、整词判定 |
| 规范化 | `unicode-normalization` | `0.1` | 标题锚点 slug 的 NFC 规范化（理由：标准库不提供 Unicode 规范化） |
| Emoji 短码 | `emojis` | `0.9` | `:shortcode:` 到 emoji 的静态映射（理由：避免自行维护 Unicode emoji 短码表） |
| Markdown 解析 | `pulldown-cmark`（offset iterator） | `0.13` | CommonMark 0.31.2 / GFM 词法与源区间；Sumi 在其上实现方言扩展、增量重解析与节点身份 |
| 编码 | `encoding_rs` + `chardetng` | `0.8` / `1.0` | BOM/UTF-8 判定、约 20 种传统代码页、置信度检测 |
| 正则 | `fancy-regex` | `0.21` | 文档查找替换与工作区搜索的统一正则合同（前后查找、命名组） |
| 工作区搜索 | `ignore` + `grep-searcher` + `grep-matcher` | `0.4` / `0.1` / `0.1` | 进程内遍历与按行搜索，匹配器包装 `fancy-regex` |
| 文件监视与回收站 | `notify` / `trash` | `9` / `5` | 外部修改检测、文件树刷新、删除进回收站 |
| 容器 | `zip` | `9` | `.textpack` 解压与回写 |
| 数学排版 | RaTeX（`ratex-parser`、`ratex-layout`、`ratex-svg` 等） | `0.1.16` | KaTeX 兼容布局，SVG 输出；编号/引用/宏层由 Sumi 实现 |
| 图表 | `merman` | `0.11` | Mermaid 11.x 解析、确定性布局与 SVG；`flow` / `sequence` 为 Sumi 原生移植 |
| 代码高亮 | `syntect` + `two-face`（与 `gpui-component` 高亮器同源语法集） | 随 `gpui-component` | 约 110 种高亮模式；tree-sitter 语法用于 Markdown 源码模式 |
| 代码缩进 | `tree-sitter` + 各语言语法 crate（bash、c、cpp、css、go、html、java、javascript、json、python、rust、typescript） | `0.26` | 在 `sumi-render` 中为代码块提供语言感知的“自动缩进”，不依赖 GPUI（理由：缩进需要语法树，syntect 只产出 token；与 `gpui-component` 使用同一 tree-sitter 版本线）（[A5](#a5)） |
| HTML | `html5ever` | `0.40` | 原始 HTML 安全子集解析、粘贴 HTML 转 Markdown |
| 导出排版 | `parley` + `fontique` | `0.14` | 导出与打印的无头文本排版与字体回退 |
| PDF | `krilla` + `krilla-svg` | `0.8` | 可搜索文字、标题书签、元信息、SVG 公式与图表嵌入 |
| 栅格 | `resvg` / `tiny-skia` / `image` | `0.47` / `0.12` / `0.25` | 图像导出、SVG 栅格化、图片解码与尺寸探测（采用 `0.47` 的理由：它是 `krilla-svg 0.8` 所依赖的 `resvg` / `usvg` 版本线，同一份解析后的 SVG 树同时供 PDF 与栅格输出使用） |
| 字形轮廓 | `skrifa` | `0.49` | 栅格化导出排版时读取 `parley` 所选字体的字形轮廓，并为 PDF 计算可变字体轴值（理由：与 `fontique 0.14` 同一 `read-fonts` 版本线；`tiny-skia` 不提供文字渲染） |
| 拼写检查 | `spellbook` + `whatlang` | `0.4` / `0.18` | Hunspell 兼容词典、按需下载词典、语言自动检测 |
| 剪贴板 | GPUI 剪贴板 + `arboard` | `3.7` | 纯文本/图片走 GPUI；HTML 富文本格式走 `arboard` |
| 单实例 | `interprocess` | `2.4` | 本地 socket / 命名管道转交启动参数 |
| 设置 | `serde` + `serde_json` + `jsonc-parser` | `1` / `1` / `0.34` | `conf.user.json`（允许注释）与偏好设置存储 |
| 联网 | `ureq`（rustls） | `3.5` | 检查 GitHub Releases 更新、下载安装包、拼写词典与上传工具下载；编辑器加载文档中的远程图片（`sumi-editor`，[网络与隐私](design/quality.zh.md#network-privacy)） |
| MathML | `pulldown-latex` | `0.8` | “复制为 MathML”的 TeX → MathML 转换（[A17](#a17)） |
| macOS 平台桥接 | `objc2` / `objc2-foundation` | `0.6` / `0.3` | 系统文件版本（NSFileVersion）等 GPUI 未提供的 macOS 能力（[A18](#a18)） |
| 哈希与原子写入 | `sha2` / `tempfile` / `directories` | `0.11` / `3` / `6` | 磁盘基线 hash、安装包校验、同目录临时文件 + 原子替换、用户数据目录 |
| 本地时间 | `chrono`（GPUI 已依赖） | `0.4` | 草稿文件名（`日期-文件名.md`）所需的本地日期与时区偏移 |
| 国际化 | `rust-i18n`、`sys-locale` | `4.2`、`0.3` | 界面文案本地化资源；默认“跟随系统”语言所需的系统界面语言检测 |
| 观测 | `tracing` + `tracing-subscriber` + `tracing-appender` | `0.1` / `0.3` / `0.2` | 本地日志（不记录正文、凭据与剪贴板，[网络与隐私](design/quality.zh.md#network-privacy)） |
| 外部转换器 | Pandoc（不随包分发，需 ≥ 2.0） | — | 导入与 Pandoc 格式导出，以参数方式调用 |

<a id="process-and-threading"></a>

## 3. 进程与线程模型

- **单进程、多窗口**：每个系统窗口是同一进程内的一个 GPUI 窗口，窗口内同时只有一个活动文档（[窗口模型](design/workspace.zh.md#window-model)）。应用为单实例，二次启动经 `interprocess` 本地通道把参数转交给已运行实例（[启动恢复](design/product.zh.md#startup-restoration)、[启动参数与文件关联](design/product.zh.md#launch-arguments-file-associations)）。
- **主交互线程**：即 GPUI 前台线程，负责输入、布局与绘制。每个文档批处理连续占用不得超过 8 ms，超出则在事务边界让出（[优先级与并发](design/rendering.zh.md#priority-concurrency)）。
- **后台执行**：解析之外的昂贵工作（公式、图表、图片解码、目录扫描、搜索、导出、保存写盘）运行在 GPUI 后台执行器上。无头 crate 只暴露同步函数、取消令牌与调度策略接口，由 `sumi-app` 注入 GPUI 执行器；无头测试注入确定性执行器与受控时钟（[验收原则](design/acceptance.zh.md#acceptance-principles)）。
- **外部进程**：Pandoc、图片上传命令、导出后命令与自定义导出命令按[外部进程](design/quality.zh.md#external-processes)运行；它们只来自用户配置，进程退出码不代表目标有效。
- **无特权进程**：Sumi 以当前用户权限运行，不安装系统服务。

<a id="workspace-module-layout"></a>

## 4. Workspace 模块划分与依赖拓扑

```mermaid
flowchart BT
    text["sumi-text"]
    syntax["sumi-syntax"]
    document["sumi-document"]
    config["sumi-config"]
    theme["sumi-theme"]
    render["sumi-render"]
    persist["sumi-persist"]
    workspace["sumi-workspace"]
    host["sumi-host"]
    export["sumi-export"]
    spell["sumi-spell"]
    net["sumi-net"]
    editor["sumi-editor"]
    app["sumi-app"]

    syntax --> text
    document --> syntax
    theme --> config
    render --> document
    render --> theme
    persist --> document
    persist --> config
    workspace --> text
    workspace --> config
    export --> render
    export --> host
    spell --> config
    net --> config
    editor --> render
    editor --> spell
    app --> editor
    app --> persist
    app --> workspace
    app --> export
    app --> net
```

### 各 crate 职责与边界红线

| Crate | 类型 | 核心职责 | 依赖约束 |
| --- | --- | --- | --- |
| `sumi-text` | lib | Rope 文本缓冲、LF 规范化与原换行记录、Unicode 标量偏移与字素边界、BOM / 编码检测与编解码、最终换行属性（[度量约定](design/product.zh.md#measurement-conventions)、[保存规则](design/document.zh.md#save-rules)、[最终换行](design/document.zh.md#final-newline)） | 零 GPUI；不可编码字符必须报错，不能静默替换 |
| `sumi-syntax` | lib | Markdown 方言（[Markdown 语言与语法规则](design/document.zh.md#markdown-language-syntax-rules)、[Markdown方言与文本位置](design/document.zh.md#markdown-dialect-text-positions)）：块解析优先级、内联标记、扩展、严格模式、增量重解析、节点身份复用、标记文本与可视文本映射原语、保真序列化 | 零 GPUI；只依赖 `sumi-text` 与 `pulldown-cmark` 等纯库 |
| `sumi-document` | lib | 文档记录（Document / Block / InlineToken / Selection / ScrollAnchor）、事务合同、修订与 epoch、dirty 判定、撤销历史（[撤销、重做与历史](design/editing.zh.md#undo-redo-history)）、编辑命令语义（Enter / Backspace / Tab / 交互语法转换 / 表格命令，[输入路由与块级编辑规则](design/editing.zh.md#input-routing-block-level-editing-rules)、[表格编辑](design/editing.zh.md#table-editing)）、大纲 / 目录 / 脚注 / 字数索引（[大纲、目录、引用和统计](design/workspace.zh.md#outline-table-contents-references-statistics)）、文档查找替换（[文档查找](design/workspace.zh.md#document-find)、[替换](design/workspace.zh.md#replace)） | 零 GPUI；确定性文本向量必须可在此层无头执行 |
| `sumi-config` | lib | 默认设置（[首次启动与默认设置](design/product.zh.md#first-launch-default-settings)）、偏好设置与高级配置、参数优先级（[参数优先级](design/product.zh.md#setting-precedence)）、文件级设置、快捷键映射、设置迁移（[设置存储与迁移](design/document.zh.md#settings-storage-migration)）、用户数据目录布局（[安装与目录](design/product.zh.md#installation-directories)） | 零 GPUI；读取即归一化为有效设置对象 |
| `sumi-theme` | lib | 主题 JSON 架构（界面颜色 Token + 正文排版 / 布局 Token）、五套内置主题与随包字体、用户覆盖、深色模式主题切换、正文最大宽断点、为 HTML 导出编译 CSS（[视觉系统、主题与响应式规则](design/interface.zh.md#visual-system-themes-responsive-rules)、[主题和用户样式](design/settings.zh.md#themes-user-styles)） | 零 GPUI；`sumi-app` 负责把 Token 映射到 `gpui-component` 主题 |
| `sumi-render` | lib | 派生渲染：RaTeX 公式与编号宏层、merman 与 `flow` / `sequence` 图表、代码高亮 Token、HTML 安全子集元素树、图片路径解析；任务身份、优先级与并发上限、64 MiB 呈现缓存、取消与清理（[初次、增量与派生渲染](design/rendering.zh.md#initial-incremental-derived-rendering)、[异步任务、缓存和渲染屏障](design/rendering.zh.md#asynchronous-tasks-caching-rendering-barriers)、[数学公式设计](design/rendering.zh.md#math-design)及其后的图表、HTML 与图片章节） | 零 GPUI；输出 SVG / 矢量显示列表 / Token 区间，不持有视图实例 |
| `sumi-persist` | lib | 显式保存流程、原子写入、磁盘基线、自动保存、草稿备份与恢复、外部修改判定、临时资源清单清理（[保存、自动保存、恢复和外部冲突](design/workspace.zh.md#saving-autosave-recovery-external-conflicts)、[取消与清理](design/rendering.zh.md#cancellation-cleanup)） | 零 GPUI；只经由宿主能力边界访问文件 |
| `sumi-workspace` | lib | 工作区、文件树与文件列表扫描、过滤与排序、最近记录、文件监视、新建 / 重命名 / 复制 / 移动 / 删除、`.textbundle` / `.textpack`、快速打开索引、工作区全文搜索（[文件库、工作区和文件系统操作](design/workspace.zh.md#file-library-workspace-file-system-operations)、[快速打开](design/workspace.zh.md#quick-open)、[工作区内容搜索](design/workspace.zh.md#workspace-content-search)） | 零 GPUI；资源预算见[资源预算](design/quality.zh.md#resource-budgets) |
| `sumi-host` | lib | 平台能力适配：单实例与参数转交、文件关联与跳转列表、外部打开与在文件管理器中显示、平台打印提交、外部进程运行（Windows UTF-8 代码页）、Pandoc 探测；[逻辑宿主能力](design/workspace.zh.md#logical-host-capabilities)的类型化请求 / 响应 / 错误合同 | 零 GPUI；平台实现隔离在 `src/platform/{windows,macos,linux}/` |
| `sumi-export` | lib | 导出配置模型、HTML 构造、无头分页排版（`parley`）、`krilla` PDF、图像导出、打印用 PDF、Pandoc native 生成与调用、自定义命令、导入（[导出、打印与格式能力](design/export.zh.md#export-printing-format-capabilities)、[导入](design/workspace.zh.md#import)、[导入映射](design/document.zh.md#import-mapping)、[导出方言](design/document.zh.md#export-dialects)） | 零 GPUI；只读取冻结的文档快照 |
| `sumi-spell` | lib | `spellbook` 词典加载、内置英文词典、按需下载词典、用户词典、语言自动检测（[拼写检查与词典](design/settings.zh.md#spell-checking-dictionaries)） | 零 GPUI |
| `sumi-net` | lib | 检查 GitHub Releases 更新（含可选预发布版本）、安装包下载与 SHA-256 校验、拼写词典与上传工具下载（[欢迎页、更新与帮助](design/product.zh.md#welcome-updates-help)、[网络与隐私](design/quality.zh.md#network-privacy)） | 零 GPUI；所有联网行为受设置开关约束，不读取文档内容 |
| `sumi-editor` | lib | GPUI 编辑表面：即时预览块视图与内联装饰、标记展开、选择与插入点绘制、IME、专用编辑表面（代码 / 公式 / HTML / 表格 / 图片）、源代码模式表面、可见区懒加载与滚动锚点（[编辑规格](design/editing.zh.md)） | 依赖 `gpui-kit`；只做输入路由与呈现，编辑语义调用 `sumi-document` |
| `sumi-app` | bin | 组合根：窗口与单实例、壳层布局、覆盖层层级、命令注册与菜单 / 快捷键、各功能切片、多窗口同文档同步枢纽、国际化与帮助文档 | 依赖全部 crate；各功能切片之间禁止互相 import 内部实现 |

<a id="ui-architecture"></a>

## 5. UI 层结构（`sumi-app` 与 `sumi-editor`）

`sumi-app` 采用 **Shell + 垂直功能切片**：

```text
crates/sumi-app/src/
├── main.rs                  # 入口：Windows GUI 子系统标记，委托 bootstrap
├── bootstrap.rs             # 单实例与参数转交、设置加载、主题与字体注册、GPUI 执行器注入
├── commands/                # 命令注册表（命令与快捷键规格）：命令 ID、启用条件、菜单树、默认与自定义快捷键
├── sync/                    # 多窗口同文档同步枢纽：增量广播与 500 ms 全文补偿
├── shell/
│   ├── window.rs            # 窗口根视图：侧栏列 + 标题区—正文视口—状态栏纵列
│   ├── chrome.rs            # 经典 / 一体化窗口样式、AppMenuBar、TitleBar
│   ├── layers.rs            # 覆盖层层级与模态输入屏蔽
│   ├── responsive.rs        # 响应式断点与滚动锚点保持
│   └── notifications.rs     # 通知横幅、保存失败横幅、缩放提示
└── features/                # 各功能域自持 Entity、输入状态与滚动句柄
    ├── sidebar/             # 标签区、文件树、文件列表、大纲、工作区搜索、底栏
    ├── status_bar/          # 模式开关、字数弹层、拼写弹层
    ├── find_bar/            # 查找替换栏
    ├── quick_open/          # 快速打开
    ├── file_menu/           # 一体化样式的文件菜单面板
    ├── outline_float/       # 浮动大纲
    ├── editor_toolbar/      # 编辑器工具栏
    ├── preferences/         # 偏好设置窗口
    ├── file_settings/       # 文件设置窗口
    ├── export/              # 导出设置与进度
    ├── welcome/             # 欢迎页（界面语言）与更新窗口
    └── recovery/            # 草稿恢复与外部修改提示
```

约束：

1. **局部状态私有化**：输入框、展开状态、搜索词、滚动句柄与局部弹层归属各自功能切片的 GPUI `Entity`；根视图不堆积跨功能字段，也不维护全局弹窗大枚举。
2. **命令驱动**：菜单、右键菜单、工具栏、快捷键与状态栏按钮只派发命令 ID；命令处理调用对应无头 crate 的唯一业务入口。
3. **正文编辑表面隔离**：`sumi-editor` 不读写文件、不访问设置存储，只接收文档会话、有效设置与主题快照，输出事务请求与视图事件。
4. **派生结果按身份提交**：视图只接受已通过身份校验的派生结果；未变化块保留视图身份、媒体加载状态与专用编辑器实例（[局部更新规则](design/rendering.zh.md#local-update-rules)）。

<a id="core-subsystems"></a>

## 6. 核心子系统

<a id="document-core"></a>

### 6.1 文档内核（`sumi-text` / `sumi-syntax` / `sumi-document`）

- 每个打开的文档会话持有 `documentId`、`epoch`、`revision`、Rope 文本、块索引、`FileInfo`、`DiskBaseline` 与恢复状态（[权威状态](design/document.zh.md#authoritative-state)、[核心记录](design/document.zh.md#core-records)）。
- 事务按“验证基线 → 规范化编辑区间 → 应用文本修改 → 更新解析结构 → 计算选择映射 → 记录历史 → 标记派生失效 → 发布提交事件”的固定顺序提交，任一步失败不提交部分结果（[事务合同](design/document.zh.md#transaction-contract)）。
- 解析以 `pulldown-cmark` 的带偏移事件流为词法基础；Sumi 负责方言扩展、块解析优先级、增量重解析至容器边界稳定、节点身份复用，以及未编辑区间按原文片段写出的保真序列化（[解析、序列化与文本保真](design/document.zh.md#parsing-serialization-text-fidelity)）。方言合同以规格为准，解析库只是实现手段；`pulldown-cmark` 与规格冲突时由 Sumi 层覆盖。
- 编辑命令（Enter、Backspace / Delete、Tab、交互语法转换、自动配对、表格操作）在 `sumi-document` 中以纯函数实现，输入为文本、选择与有效设置，输出为事务；视图层只负责把键盘、IME 与指针事件路由到这些命令。

<a id="rendering-pipeline"></a>

### 6.2 派生渲染与任务调度（`sumi-render` / `sumi-editor`）

- 渲染分为文本可用、模型有效、基础视图已提交、可见区域资源稳定、导出资源稳定五个可单独等待的就绪阶段（[渲染阶段](design/rendering.zh.md#rendering-stages)）。
- dirty 队列按（文档 ID、epoch、节点 ID、scope）去重，普通周期 200 ms、忙碌模式 500 ms；布局遵循先测量后变更，每帧最多提交一次布局批次（[统一调度](design/rendering.zh.md#unified-scheduling)）。GPUI 的帧回调即“可见帧”。
- 昂贵数学 / 图表任务每文档并发 2、全应用 4，图片解码并发 4，目录读取并发 8；缓存键包含渲染器类别、规范化输入、方言 / 宏 / 选项、字体度量版本、主题修订与显示模式；全局呈现缓存 64 MiB，按最近使用淘汰（[优先级与并发](design/rendering.zh.md#priority-concurrency)、[缓存键](design/rendering.zh.md#cache-keys)）。
- `sumi-render` 输出与 GPUI 无关的结果（SVG、矢量显示列表、Token 区间、HTML 元素树）；`sumi-editor` 负责把它们转换为 GPUI 元素并在可见区懒创建专用编辑器实例（[懒加载和卸载](design/editing.zh.md#lazy-loading-unloading)）。
- 导出与编辑共用 `sumi-render` 的派生结果与缓存规则，但导出基于冻结快照与导出主题独立求值（[保存与导出屏障](design/rendering.zh.md#save-export-barriers)）。

<a id="editing-surfaces"></a>

### 6.3 编辑表面（`sumi-editor`）

- **即时预览**：按块构建 GPUI 视图，插入点进入语法时展开标记、离开后折叠；双向位置映射遵循 affinity 规则（[标记文本和可视文本映射](design/document.zh.md#markup-text-visual-text-mapping)、[选择、光标和标记展开](design/editing.zh.md#selection-cursor-markup-expansion)）。文本输入与组合输入经 GPUI 平台输入处理器（marked text / 组合区间）进入，提交前不进入权威文本（[输入法组合](design/editing.zh.md#ime-composition)）。
- **代码块与源代码模式**：使用 `gpui-component` 的代码编辑器输入组件（Rope + tree-sitter + syntect 高亮），配置行号、自动折行、括号闭合、搜索与 Markdown 列表延续（[专用编辑表面与全文标记文本模式](design/editing.zh.md#dedicated-editing-surfaces-full-markup-text)）；见 [A5](#a5)。
- **公式、HTML、表格、图片**：各自是独立输入表面，提交到同一文档修订与逻辑位置体系，撤销按[标记文本模式历史](design/editing.zh.md#markup-text-mode-history)分域。
- **表面切换**：切换前必须提交当前表面，提交成功后才隐藏；新表面初始化失败时恢复旧表面与选择（[表面切换](design/editing.zh.md#surface-switching)）。

<a id="workspace-and-persistence"></a>

### 6.4 工作区与持久化（`sumi-workspace` / `sumi-persist`）

- 保存经同目录临时文件 → `sync_all` → 原子替换写入；`DiskBaseline` 以内容 hash 判定一致性，修改时间不能独立证明一致（[核心记录](design/document.zh.md#core-records)、[保存、自动保存、恢复和外部冲突](design/workspace.zh.md#saving-autosave-recovery-external-conflicts)）。
- 保存屏障只要求编辑表面文本已提交、模型与文本一致；导出屏障另需等待可视资源（[内容就绪屏障](design/document.zh.md#content-ready-barriers)）。
- 草稿备份始终开启，存放于用户数据目录；清理只作用于有清单记录、位于应用管理目录且未被当前任务引用的文件（[取消与清理](design/rendering.zh.md#cancellation-cleanup)）。
- 文件监视基于 `notify`，带事件序号；`.textpack` 不参与外部修改检测（[目录与压缩容器](design/document.zh.md#directory-archive-containers)）。
- 容器：`sumi-workspace` 负责 `.textbundle` / `.textpack` 格式；`sumi-persist` 负责会话与保存流程，通过自有的 `ContainerIo` trait 访问容器格式，由 `sumi-app` 基于 `sumi-workspace` 实现（DAG 中没有 `sumi-persist` → `sumi-workspace` 边）。容器会话的文档路径是容器本身，正文成员以原子方式读写；`.textpack` 解压到应用临时目录下由 `TempRegistry` 登记的任务目录，保存时重新打包并原子替换原压缩包。磁盘基线对 `.textbundle` 取正文成员（外部修改检查比较正文），对 `.textpack` 取压缩包（仅记录，不报告外部修改）。

<a id="multi-window-sync"></a>

### 6.5 多窗口同步（`sumi-app/sync`）

同一文档在多个窗口打开时，每个窗口持有各自的文档会话与撤销栈。获得焦点的窗口是编辑来源，其已提交事务以增量消息（文档身份、来源窗口、编辑内容）经进程内类型化通道广播，其他窗口以 origin 为“窗口同步”的事务回放；另以 500 ms 防抖的全文同步补偿，无法应用增量时以全文为准（[多窗口与同步](design/workspace.zh.md#multiple-windows-synchronization)）。同步事务不触发重复保存，选择与滚动各窗口独立。

<a id="host-capabilities"></a>

### 6.6 宿主能力边界（`sumi-host`）

[逻辑宿主能力](design/workspace.zh.md#logical-host-capabilities)（打开、保存、监视、读取附件、设置读写、导出、任务取消、窗口操作、外部打开）在同一进程内实现为类型化 Rust API，而不是跨进程 IPC；但授权与数据校验不能省略。所有响应携带 `requestId`、成功数据或稳定错误码、可本地化 `messageKey`、`retryable` 与必要细节；未知请求、错误字段与无效来源一律拒绝（[错误与订阅](design/workspace.zh.md#errors-subscriptions)）。

<a id="settings-and-themes"></a>

### 6.7 设置、主题与国际化（`sumi-config` / `sumi-theme`）

- 设置优先级固定为：产品默认值 → 全局偏好设置（含高级配置文件）→ 当前文件设置 → 会话临时状态；不存在工作区级设置层（[参数优先级](design/product.zh.md#setting-precedence)）。
- 偏好设置与高级配置位于用户数据目录：`conf/conf.user.json`（JSON，允许注释），缺失项回落到随包的 `conf.default.json`；升级时按版本号执行一次性迁移（[设置存储与迁移](design/document.zh.md#settings-storage-migration)）。
- 主题为 JSON 文件，包含 `gpui-component` 界面颜色 Token 与 Sumi 正文排版 / 布局 Token；用户覆盖文件与优先级见 [A1](#a1)。五套内置主题：清简（默认）、墨夜、纸页、书卷、轻刊，随包字体为 Open Sans、PT Serif、Vollkorn、Merriweather、Lato（均为 OFL 许可）。
- 界面语言默认跟随系统，文案全部来自 `rust-i18n` 本地化资源；修改语言后重启生效（[国际化](design/quality.zh.md#internationalization)）。语言包按版本路线逐步补齐（见[版本与发布](release.zh.md#versioned-roadmap)）。

<a id="export-pipeline"></a>

### 6.8 导出与打印（`sumi-export`）

导出先执行与保存相同的文本提交屏障，成功后冻结最新修订，再等待代码样式、数学、图表、图片、字体等资源，期限 30 秒（[保存与导出屏障](design/rendering.zh.md#save-export-barriers)）。内置格式（PDF、HTML、无样式 HTML、图像）由 Sumi 渲染：HTML 由文档结构生成并附带由主题 Token 编译的 CSS；PDF、图像与打印共用 `parley` 分页排版结果，分别经 `krilla`、`tiny-skia` / `resvg` 与平台打印服务输出（[A7](#a7)）。Pandoc 格式由 Sumi 生成 Pandoc native 后以参数调用 Pandoc；自定义命令只来自用户配置。

<a id="online-services"></a>

### 6.9 联网服务（`sumi-net`）

联网行为仅限[网络与隐私](design/quality.zh.md#network-privacy)所列：自动检查更新（默认开，读取项目 GitHub Releases，可选包含预发布版本）、拼写词典（来自公开 Hunspell 词典仓库）与上传工具按需下载。Sumi 不设试用、许可证激活或项目方服务器，不发送使用统计或崩溃报告。文档内远程图片与嵌入资源由编辑器按规格直接加载，不经过 `sumi-net`。

<a id="design-adaptations"></a>

## 7. 设计适配

产品规格以浏览器 / Electron 技术为隐含背景的少数机制无法在 GPUI 中原样实现。下表是**唯一允许**的适配清单；规格章节中以“技术栈适配（A#）”标注并链接到此处。未列入本表的行为必须按规格原样实现。新增适配必须先修改本表并说明对用户可观察行为的影响。

| ID | 规格中的机制 | Sumi 实现 | 对可观察行为的影响 |
| --- | --- | --- | --- |
| <a id="a1"></a>A1 | CSS 主题、`base.user.css`、`<主题名>.user.css`、主题 CSS 变量（侧栏宽度、`--blur-text-color`、图表主题与选项） | JSON 主题文件 `themes/<theme-id>.json`（Zed / `gpui-component` 风格），含界面颜色 Token 与正文排版 / 布局 Token；用户覆盖 `themes/base.user.json` 与 `themes/<theme-id>.user.json`；CSS 变量改为主题 Token（如 `sidebar.width`、`focus.blurText`、`diagram.*`）；HTML 导出时由 Token 编译 CSS | 主题优先级、五套内置主题的版式与断点不变；用户覆盖只能改变表现。用户样式的书写格式由 CSS 改为 JSON（已有 CSS 用户样式不被读取） |
| <a id="a2"></a>A2 | 高级配置 `flags`（Chromium 启动参数）及调试端口限制 | 移除；`conf.user.json` 其余字段不变 | 无 Chromium 参数可配置 |
| <a id="a3"></a>A3 | MathJax（TeX 输入、SVG 输出、AMS、xypic、MathML） | RaTeX 负责 KaTeX 兼容布局与 SVG；Sumi 在其上实现自动编号、`\label` / `\ref` / `\eqref` / `\tag` / `\notag`、文档级宏定义、别名表与 physics 宏集 | **偏差**：不支持 xypic 交换图，显示可见诊断并保留源文本；辅助技术读取由 TeX 源生成的朗读文本，而不是 MathML |
| <a id="a4"></a>A4 | mermaid.js、flowchart.js、js-sequence-diagrams | `merman`（Mermaid 11.x 语法、确定性布局、SVG、手绘风格）；`flow` 与 `sequence` 为 Sumi 原生 Rust 移植，接受同样的语法与主题 | 图表布局细节以 merman 为准；规格中的语法支持集、错误与安全规则不变 |
| <a id="a5"></a>A5 | CodeMirror（代码块、源代码模式） | `gpui-component` 代码编辑器输入组件；syntect + two-face 高亮覆盖约 110 种模式；tree-sitter 语法用于 Markdown 源码模式与语言感知缩进 | **偏差**：无 tree-sitter 语法的语言，“自动缩进”退化为沿用 / 调整上一行缩进（花括号类语言按括号调整；YAML、Ruby 等不以括号分块的语言保持原样）。具备语法的语言：Rust、JavaScript、TypeScript/TSX、JSON、CSS、C、C++、Java、Go、Python、Shell、HTML；**偏差**：与 `fancy-regex` 配套的 two-face 语法集没有 PowerShell 语法，PowerShell 代码块可识别（别名 `ps1`、`pwsh`、`ps`）但不高亮 |
| <a id="a6"></a>A6 | 浏览器 DOM 渲染原始 HTML，iframe、video、audio 嵌入播放 | 原生 GPUI HTML 安全子集渲染（规格允许的标签与属性，解析时清洗）；iframe、video、audio 显示占位卡片（来源地址 + “在外部打开”） | **偏差**：嵌入内容不在正文内播放。原因：WebView 在 Windows 上无法被 GPUI 场景裁剪或覆盖绘制 |
| <a id="a7"></a>A7 | 浏览器打印引擎生成 PDF、打印与图像截图 | `parley` 无头分页排版 → `krilla` 写 PDF（可搜索文字、标题书签、元信息、纸张、页边距、页眉页脚变量、顶级标题分页）；打印 = 生成同一 PDF 并提交平台打印服务 / 系统打印对话框；图像导出栅格化同一排版结果；主题的打印样式改为主题 Token | 分页细节以 Sumi 排版引擎为准；配置字段与默认值不变 |
| <a id="a8"></a>A8 | Chromium 内置 Hunspell 拼写检查 | `spellbook`（纯 Rust、Hunspell 词典兼容）；内置 en_US 与 en_GB，其他词典按需下载；用户词典；`whatlang` 语言检测；源代码模式的下划线使用 gpui-component 代码编辑器的文本装饰显示（其拼写检查接口只在普通输入框中绘制） | 仓库中的布列塔尼语、丹麦语、加利西亚语、亚美尼亚语、国际语（Interlingua）、拉丁语、蒙古语、尼泊尔语、土耳其语词典无法被锁定版本的 `spellbook` 加载，不提供 |
| <a id="a9"></a>A9 | Electron 原生菜单、系统滚动条、自绘标题区 | Windows / Linux 经典样式：系统标题栏 + `gpui-component` `AppMenuBar` 绘制的菜单栏（Alt 助记符、`autoHideMenuBar`）；macOS：由同一命令表生成原生应用菜单；一体化样式：`gpui-component` `TitleBar`；滚动条由 GPUI 绘制，位置不变 | 菜单语义、顺序与快捷键不变；经典样式的菜单栏绘制在客户区内，正文视口与侧栏上边界改为菜单栏下沿 |
| <a id="a10"></a>A10 | Electron 多格式剪贴板 | GPUI 剪贴板处理纯文本与图片，`arboard` 处理 HTML 富文本格式；HTML → Markdown 经 `html5ever` 解析并清洗 | 无 |
| <a id="a11"></a>A11 | 随包 `rg` 可执行文件、浏览器正则引擎 | ripgrep 库 crate（`ignore`、`grep-searcher`）进程内搜索，匹配器包装 `fancy-regex`；文档查找同样使用 `fancy-regex` | 正则合同（[正则合同](design/workspace.zh.md#regular-expression-contract)）不变 |
| <a id="a12"></a>A12 | Electron 单实例锁与参数转交 | 单实例锁 + `interprocess` 本地 socket / 命名管道 | 无 |
| <a id="a13"></a>A13 | Electron 自动更新器 | `sumi-net` 下载安装包、校验 SHA-256；Windows 以 NSIS 静默安装后重启 | 无 |
| <a id="a14"></a>A14 | 编辑器进程内崩溃报告组件 | 不打包崩溃上报组件，只写本地崩溃日志 | 无（规格默认即不发送） |
| <a id="a15"></a>A15 | 以网页实现的偏好设置、文件设置与欢迎页 | 基于 `gpui-component`（setting、form、dialog 等）构建的 GPUI 窗口 / 面板 | 分组、字段顺序与响应式断点不变 |
| <a id="a16"></a>A16 | 浏览器输入事件（composition / beforeinput 等） | GPUI 平台输入处理器（marked text 与组合区间）；规格中的输入事件改述为平台无关的组合开始 / 更新 / 提交 / 取消 | 无 |
| <a id="a17"></a>A17 | MathJax 生成 MathML 供“复制为 MathML” | `pulldown-latex` 将同一 TeX 源转换为 MathML | 无 |
| <a id="a18"></a>A18 | Electron 提供的 macOS 文档版本（浏览所有版本 / 恢复到） | `sumi-host` macOS 平台层经 `objc2-foundation` 接入 NSFileVersion | 无 |
| <a id="a19"></a>A19 | Chromium 开发者工具、“检查元素” | 启用调试时打开 GPUI 界面检查器（`gpui-kit` `inspector` 特性），否则菜单项禁用 | 发布构建默认不提供检查器 |
| <a id="a20"></a>A20 | 网页图标字体 | 随应用分发的 SVG 图标集（`gpui-component` `Icon` + GPUI Kit 资源，另加 Sumi 自有图标） | 尺寸与颜色规则不变 |
| <a id="a21"></a>A21 | Electron 主进程与宿主能力（打开、保存、备份、监视、导出）的跨进程 IPC | 同进程宿主层：[逻辑宿主能力](design/workspace.zh.md#logical-host-capabilities) 以类型化 Rust API 提供（`sumi-host` 合同，文件访问经 `sumi-persist` / `sumi-workspace` 的文件系统边界），不走 IPC 消息 | 无：请求身份、校验与错误合同不变 |
| <a id="a22"></a>A22 | 主题正文的 CSS `text-align: justify`（书卷） | GPUI 文本排版只支持左、居中、右对齐；编辑器中两端对齐的正文按左对齐排版，导出的 HTML 保留主题 CSS 中的 `text-align: justify` | **偏差**：实时预览与源代码模式中书卷正文不做两端对齐 |
| <a id="a23"></a>A23 | 将打印 PDF 提交到平台打印服务/系统打印对话框 | 工作区禁止 `unsafe` 代码，Sumi 不直接调用平台打印 API；分页打印 PDF 写入临时目录后用系统默认 PDF 查看器打开，由其打印对话框决定打印机、纸张、范围与份数。状态横幅只说明已交给查看器，不声称已打印 | **偏差**：打印多一步（在查看器中选择打印） |
| <a id="a24"></a>A24 | 由浏览器页面缩放实现的整窗缩放（Electron `webContents` 缩放系数） | GPUI 不能在运行时覆盖设备缩放系数。缩放改变窗口 rem 尺寸（即 `gpui-component` 界面字号，所有以 rem 计的控件尺寸随之变化）；Sumi 自己的界面尺寸以 rem 给出（菜单栏、侧边栏、状态栏、查找栏、快速打开），编辑器正文按窗口宽度为 `1 / 缩放` 时排版，并按缩放比例放大字号、宽度与内边距 | 细线边框、滚动条与少数固定像素的 `gpui-component` 细节保持原尺寸；其余部分按固定缩放档位缩放 |
| <a id="a25"></a>A25 | 源代码模式下的专注模式弱化当前行以外的全部文字（经 CodeMirror 应用 `--blur-text-color`） | 源代码模式编辑器（`gpui-component` 代码编辑器，[A5](#a5)）没有不在每次插入点移动时重新解析全文的逐行前景色接口；专注模式在其中不弱化文字。实时预览中的代码块按规格只保留当前行颜色 | **偏差**：源代码模式不显示专注模式的弱化效果 |
| <a id="a26"></a>A26 | “保持窗口在最前端”与系统表情面板所依赖的 Electron 窗口与应用 API | GPUI 没有让窗口置顶的 API，且仅在 macOS 上能打开系统表情面板。直接调用平台 API 需要 `unsafe` 代码，而工作区禁止使用，因此在 GPUI 提供相应能力之前菜单中不放置这些入口 | **偏差**：所有平台均无“视图 → 保持窗口在最前端”以及一体化标题区的“取消置顶”按钮；“编辑 → 表情与符号”仅 macOS 提供（Windows 可用 Win+. 打开系统面板） |

<a id="ecosystem-reuse"></a>

## 8. 开源生态复用

| 能力域 | 复用的开源项目 | Sumi 自研薄层 |
| --- | --- | --- |
| 窗口、渲染、控件、无障碍 | GPUI + GPUI Kit（`gpui-base`、`gpui-component`） | 壳层布局、覆盖层层级、主题 Token 映射 |
| 文本与解析 | `ropey`、`unicode-segmentation`、`unicode-normalization`、`emojis`、`pulldown-cmark`、`encoding_rs`、`chardetng` | 方言扩展、增量重解析、节点身份、保真序列化 |
| 编辑表面 | `gpui-base` 文本宿主与 IME、`gpui-component` 代码编辑器 | 即时预览块视图、标记展开、专用表面切换 |
| 公式与图表 | RaTeX、merman、`pulldown-latex` | 编号 / 引用 / 宏层、`flow` / `sequence` 原生移植 |
| 代码高亮 | `syntect` + `two-face`、tree-sitter 语法 | 语言注册表与别名（[语言与别名](design/editing.zh.md#languages-aliases)） |
| 搜索与文件 | `ignore`、`grep-searcher`、`fancy-regex`、`notify`、`trash`、`zip` | 预算控制、排序、容器读写 |
| 导出 | `parley`、`fontique`、`krilla`、`resvg`、`tiny-skia`、`skrifa`、`image`、`html5ever`、Pandoc | 分页排版、导出配置与 Pandoc native 生成 |
| 拼写 | `spellbook`、`whatlang` | 词典管理与用户词典 |
| 平台集成 | `interprocess`、`arboard`、`directories`、`ureq`、`objc2` | 单实例转交、宿主能力合同、更新 |
| 观测与国际化 | `tracing` 系列、`rust-i18n` | 日志脱敏 |

<a id="key-decisions"></a>

## 9. 关键决策记录

| 日期 | 决策 | 理由 |
| --- | --- | --- |
| 2026-10-19 | 尽量以 GPUI 绘制一切并复用 GPUI Kit 控件；WebView 不承担编辑 | 主题、缩放、选择、输入法与性能只有一套实现 |
| 2026-10-19 | 主题采用 Zed 风格 JSON，不解释 CSS 主题（[A1](#a1)） | CSS 子集解释器与 GPUI 原生样式体系冲突 |
| 2026-10-20 | 公式用 RaTeX、图表用 merman、HTML 块用原生安全子集、代码缩进用 tree-sitter（[A3](#a3)、[A6](#a6)） | 无需 JS 引擎或 WebView 即可保持 GPUI 原生 |
| 2026-10-20 | 经典样式保留系统标题栏并绘制菜单栏；源代码模式复用 GPUI Kit 编辑器；侧栏搜索用 ripgrep 库 crate（[A5](#a5)、[A9](#a9)、[A11](#a11)） | GPUI 没有 Electron 原生菜单；复用成熟实现 |
| 2026-12-04 | 锁定技术栈：Rust 1.100.0、`gpui-kit =0.12.0`（`gpui-pre =0.3.15`），控件统一使用 `gpui-component` | 单一依赖固定匹配的 GPUI 快照，组件、测试与无障碍齐备 |
| 2026-12-04 | 内置 PDF / 打印 / 图像导出采用 `parley` + `krilla` 自有排版（[A7](#a7)） | 不打包浏览器即可生成可搜索、带书签的 PDF |
| 2026-12-04 | 拼写检查采用 `spellbook`（[A8](#a8)） | 跨平台行为一致，兼容 Hunspell 词典与按需下载 |
| 2026-12-04 | 项目许可证为 Apache-2.0 | 与 GPUI Kit 一致的宽松许可 |
| 2026-12-04 | Mermaid 流程图使用 merman 的 ELK 布局（`merman-elk-layered`，EPL-2.0），作为未修改的依赖引入（[A4](#a4)） | 图表规格要求 `elk` 布局；二进制发行随第三方声明附带其 EPL-2.0 声明与源码链接 |
| 2026-12-04 | 删除试用、许可证激活、官方 / 国内服务器与匿名使用信息等商业软件设计；更新改为检查项目 GitHub Releases | 开源项目不设授权门槛，不向项目方服务器发送数据 |
| 2026-12-04 | 规格按主题拆分到 `docs/design/` 各文档，各文档使用本地编号与语义锚点 | 便于独立维护与引用，不依赖原单文件章节号 |
