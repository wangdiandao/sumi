# 设置、主题、拼写与命令快捷键

[English](settings.md) | 中文

> 本文是 Sumi 产品规格的一部分。规格总览与阅读顺序见[文档索引](../index.zh.md#product-spec)；实现技术栈与设计适配见[系统架构](../architecture.zh.md#design-adaptations)。

<a id="settings-theme-management-spell-checking"></a>

## 1. 设置、主题管理和拼写检查

<a id="preferences-window"></a>

### 1.1 偏好设置窗口

"文件→偏好设置"（Primary+,）打开独立的设置窗口。布局：左侧为分组导航，顶部有搜索框；右侧为当前分组的表单，标签在左、控件在右，窄窗口时标签移到控件上方。导航顺序：文件、编辑器、图片、Markdown、导出、外观、通用。搜索100 ms尾随防抖，匹配标签、说明和选项文字，不区分大小写；命中项高亮4000 ms。部分分组顶部注明"部分选项重启后生效"（编辑器、Markdown）。

> **技术栈适配（[A15](../architecture.zh.md#a15)）**：偏好设置窗口是由 gpui-component（`setting`、表单、对话框等组件）构建的 GPUI 窗口，不是网页；分组、字段顺序与响应式断点（[响应式断点](interface.zh.md#responsive-breakpoints)、[偏好设置各分组的字段顺序](interface.zh.md#field-order-each-preferences-group)）保持不变。

<a id="settings-storage"></a>

### 1.2 设置存储

全局偏好保存在应用用户数据目录；高级配置位于`conf/conf.user.json`（"通用→高级设置→打开高级设置"打开，"重置高级设置"恢复），其默认模板`conf.default.json`包含：`defaultFontFamily`（standard/serif/sansSerif/monospace）、`autoHideMenuBar`（false）、`searchService`（右键搜索引擎列表）、`keyBinding`（自定义快捷键，见[自定义快捷键](#custom-shortcuts)）、`monocolorEmoji`（false，仅Windows）、`maxFetchCountOnFileList`（500）。高级配置修改后需重启生效。

> **技术栈适配（[A2](../architecture.zh.md#a2)）**：原默认模板中的`flags`（附加Chromium启动参数）不适用于 GPUI 应用，已移除；`conf.user.json`中的其他键不变。`autoHideMenuBar`作用于经典样式下自绘的菜单栏（[A9](../architecture.zh.md#a9)）。

首次安装时写入：Windows换行CRLF、导出保留单换行、严格模式开启、复制Markdown源码为纯文本开启。

<a id="settings-each-group-interface-order"></a>

### 1.3 各分组设置项（按界面顺序）

| 分组 | 设置项与默认值 |
|---|---|
| 文件 | 启动时（打开新文件/恢复上次关闭的文件夹/恢复上次关闭的文件和文件夹/打开指定文件夹）；大纲：左侧面板使用可折叠大纲（关）；默认文件类型（.md）；保存与恢复：自动保存（关）、侧栏切换文件时保存不询问（关）、"恢复未保存的草稿"按钮；最近使用：记录最近文件与文件夹（开）、清除按钮；拖入文件/文件夹时（文件夹：在应用中打开；Markdown文件：打开；可导入文件：导入）；文件树/文件库：显示隐藏文件（关）、文件树显示模式（支持的文件）、文件库显示模式（支持的文件）、自定义glob规则 |
| 编辑器 | 保存时的缩进大小（自动/2/3/4/5/Tab）、美化缩进（关）；自动配对括号和引号（开）、自动配对常见Markdown语法（关）；启用Emoji自动补全（开）；实时渲染：聚焦时显示简单块源码（关）；默认复制行为：复制Markdown源码为纯文本（开）、无选区时复制/剪切整行（关）；默认换行符（Windows/Linux：CRLF/LF）；拼写检查（自动检测语言/禁用/具体语言）；打字机模式：总是将插入点保持在中间（开）、关闭打字机/专注模式按钮 |
| 图片 | 插入图片时…（见[图片插入](rendering.zh.md#inserting-images)）及附加规则；首选图片语法：优先使用相对路径（关）、为相对路径添加`./`（关）、插入时自动转义图片URL（关）；图片上传设置（见[图片上传](rendering.zh.md#image-upload)） |
| Markdown | 语法偏好：严格模式（开）、标题风格（ATX）、无序列表标记（`-`）、有序列表（1. 2. 3.）；语法支持：自动链接（开）、行内公式（关）、下标、上标、高亮（关）、GitHub风格提示块（关）、图表（关）；智能标点（见[自动配对与智能标点](editing.zh.md#auto-pairing-smart-punctuation)）；代码块：显示行号（关）、自动折行（开）、使用Shift+Tab自动缩进所选代码（关）、代码缩进大小（2/3/4/5，默认4）、默认代码语言及应用时机（见[代码编辑表面](editing.zh.md#code-editing-surface)）；数学：行内公式、LaTeX分隔符`\(\)` `\[\]`（开）、代码块数学（` ```math `，关）、启用physics宏包（关）、使用旧版行内公式解析（关）、自动编号（无/ams/全部，默认无）、复制/导出为无样式HTML时（渲染的SVG/LaTeX源码）；空白与换行：段落首行缩进（关）、编辑时（可见`<br/>`开；保留连续空白与单换行）、导出/打印时（保留） |
| 导出 | 见[格式与导出配置](export.zh.md#formats-export-profiles)与[各配置字段](export.zh.md#profile-fields) |
| 外观 | 窗口样式（经典/一体化，重启生效）；字号（自动/自定义9—24 px）；缩放（57%—298%，默认100%）、使用Ctrl+鼠标滚轮缩放（关）；状态栏：显示状态栏（开）；字数统计：阅读速度（382词/分钟）；工具栏：显示编辑器工具栏（关）；主题：主题选择、深色模式使用单独主题（关）、打开主题文件夹、获取主题 |
| 通用 | 语言（跟随系统，约35种界面语言，重启生效）；更新：检查更新按钮（检查项目的GitHub Releases）、自动检查更新（开）、包含预发布版本（关）；快捷键：自定义快捷键（说明链接）；系统集成：添加/移除资源管理器"新建→Markdown"菜单项（Windows）；对话框：重置所有对话框警告；高级设置：启用调试（关）、打开/重置高级设置 |

<a id="file-settings-window"></a>

### 1.4 文件设置窗口

文件设置窗口为单个文件写入：文档（标题、作者）、编辑器（默认代码语言、换行符）、图片（图片根路径、图片复制目标）、PDF（纸张、页边距、页眉、页脚）、PDF/HTML（在head/body追加内容）。这些值保存在该文件的YAML front matter中。文件字段不得开启全局上传、执行命令或扩大文件权限。

> **技术栈适配（[A15](../architecture.zh.md#a15)）**：文件设置窗口由 gpui-component 表单与对话框组件构建；字段与写入位置不变。

<a id="themes-user-styles"></a>

### 1.5 主题和用户样式

主题是JSON主题文件，放在用户主题文件夹（"打开主题文件夹"），每个`themes/<主题ID>.json`成为"主题"菜单中的一项；同名的`themes/<主题ID>.user.json`和全局`themes/base.user.json`作为用户覆盖加载在主题之后。"获取主题"打开主题网站。内置五主题随更新覆盖，用户修改应放在`*.user.json`中。

开启"深色模式使用单独主题"后，系统处于深色模式时自动切换到用户选择的深色主题。主题可通过主题令牌控制编辑器部件（如专注模式弱化色`focus.blurText`、图表主题`diagram.*`，见[图形布局与主题](rendering.zh.md#layout-theme)、[专注模式](interface.zh.md#focus-mode)）。

> **技术栈适配（[A1](../architecture.zh.md#a1)）**：原设计中的 CSS 主题（`主题名.css`）、用户样式`主题名.user.css`/`base.user.css`与 CSS 变量，改为 Zed / gpui-component 风格的 JSON 主题文件（UI 色彩令牌加正文排版/布局令牌）、JSON 用户覆盖与主题令牌；加载顺序与[样式优先级](interface.zh.md#style-precedence)的优先级相同，用户覆盖只改变表现。

<a id="spell-checking-dictionaries"></a>

### 1.6 拼写检查与词典

拼写检查只检查自然语言正文，不检查代码、数学、URL和HTML标签。内置英语（美式、英式）词典；其他语言词典按需从公开的Hunspell词典仓库下载。

自动检测语言时，取文档前几个块约100个字符进行语言识别，置信度足够高才切换词典；中文、日文、印地文、泰文按英语检查。状态栏右侧的拼写状态按钮打开语言面板（筛选输入框、语言列表、全局设置入口）。

实时预览和源代码模式中，错误词以波浪下划线标出；光标正位于词尾的词仍在输入，不加下划线。检查在后台运行，时序见[编辑与专用渲染](quality.zh.md#editing-dedicated-rendering)，不修改文档。

右键错误词显示建议词、"学习拼写"和"忽略拼写"；右键已学习的词显示"取消学习"。选用建议词是一个撤销步骤。用户词典保存在用户数据目录；忽略的词在Sumi退出前对所有窗口有效，不保存。

在语言面板中选择未安装的语言会下载其词典；面板事先显示下载大小，随后显示进度和取消按钮。自动检测不会自行下载：检测到的语言没有已安装词典时保留当前词典，并在面板中提供下载。词典文件来自仓库的固定版本，每个文件的大小和SHA-256都与Sumi内置的值一致后才安装。词典安装完成后选择才生效；下载失败或取消时保留原来的选择。

> **技术栈适配（[A8](../architecture.zh.md#a8)）**：拼写检查由纯 Rust、兼容 Hunspell 的 `spellbook` 实现；随包词典（`.aff`/`.dic`）提供英语，其他语言词典按需下载；语言自动识别由 Sumi 实现（如 `whatlang`）；用户词典由 Sumi 维护。上述行为全部保留。

<a id="commands-shortcuts-platform-mapping"></a>

## 2. 命令、快捷键和平台映射

<a id="command-registration"></a>

### 2.1 命令注册

每个命令具有稳定ID、本地化标签、作用域、启用条件、选中状态、执行输入、历史策略和快捷键。菜单、toolbar、context menu必须调用相同命令，不能各自实现一套文本修改。

命令作用域为应用、文档、选择、块、文件系统、导出任务。依赖不可用时命令可显示配置入口，但不得返回伪成功。

<a id="menu-structure-windows-linux"></a>

### 2.2 菜单结构（Windows/Linux）

经典窗口样式下为系统菜单栏；一体化样式下由标题区的菜单按钮展开同一菜单树。快捷键列于括号中（Primary记作Ctrl）。

> **技术栈适配（[A9](../architecture.zh.md#a9)）**：Windows/Linux 经典样式保留系统标题栏，菜单栏由 gpui-component `AppMenuBar` 绘制于其下（支持 Alt 助记符与`autoHideMenuBar`）；一体化样式的标题区为 gpui-component `TitleBar`；macOS 原生应用菜单由同一命令表生成。菜单树与快捷键不变。

| 菜单 | 菜单项 |
|---|---|
| 文件 | 新建（Ctrl+N）、新建窗口（Ctrl+Shift+N）、打开…（Ctrl+O）、打开文件夹…、快速打开…（Ctrl+P）；打开最近文件›（重新打开关闭的文件 Ctrl+Shift+T、最近列表、清除项目）；使用编码重新打开›；从磁盘重新载入；保存（Ctrl+S）、另存为…（Ctrl+Shift+S）、移动到…、全部保存…；属性…、打开文件位置…、在侧栏中显示、删除…；导入…；导出›（各导出配置、使用上一次设置导出 Ctrl+Shift+E、使用上一次设置导出并覆盖、导出设置…）；打印…（Alt+Shift+P）；偏好设置…（Ctrl+,）；关闭（Ctrl+W） |
| 编辑 | 撤销（Ctrl+Z）、重做（Ctrl+Y，亦接受Ctrl+Shift+Z）；剪切/复制/粘贴；复制图片内容、复制为纯文本、复制为Markdown（Ctrl+Shift+C）、复制为HTML代码、复制但不带主题样式、粘贴为纯文本（Ctrl+Shift+V）；全选（Ctrl+A）；选择›（段落/块 Ctrl+Alt+P、行/句 Ctrl+L、样式范围 Ctrl+E、单词 Ctrl+D）；跳转›（顶部 Ctrl+Home、选区 Ctrl+J、底部 Ctrl+End、行首 Home、行尾 End；扩展选择到顶部/底部/行首/行尾）；删除、删除范围›（段落/块 Ctrl+Alt+Shift+P、行/句 Ctrl+Alt+Shift+L、样式范围 Ctrl+Alt+Shift+E、单词 Ctrl+Shift+D）；数学工具›刷新全部公式；智能标点›；换行符›（CRLF/LF、保存时插入最终换行）；空白与换行›（段落首行缩进、可见`<br/>`、保留单换行）；拼写检查…；查找和替换›（查找 Ctrl+F、查找下一个 F3、查找上一个 Shift+F3、替换 Ctrl+H）；表情与符号（Win+.） |
| 段落 | 标题1—6（Ctrl+1…6）、段落（Ctrl+0）、提升/降低标题级别（Ctrl+= / Ctrl+-）；表格›（插入表格 Ctrl+T、在上方/下方插入行（下方 Ctrl+Enter）、在左/右插入列、上移/下移行 Alt+↑/↓、左移/右移列 Alt+←/→、删除行 Ctrl+Shift+Backspace、删除列、复制表格、美化源码、删除表格）；公式块（Ctrl+Shift+M）、代码块（Ctrl+Shift+K）；代码工具›（复制代码内容、自动缩进所选代码、自动缩进全部代码）；提示块›（Note/Tip/Important/Warning/Caution）；引用（Ctrl+Shift+Q）、有序列表（Ctrl+Shift+[）、无序列表（Ctrl+Shift+]）、任务列表（Ctrl+Shift+X）；任务状态›；列表缩进›（增加缩进 Ctrl+]、减少缩进 Ctrl+[）；在上方/下方插入段落；链接引用、脚注、水平分割线、内容目录、YAML Front Matter |
| 格式 | 加粗（Ctrl+B）、斜体（Ctrl+I）、下划线（Ctrl+U）、代码（Ctrl+Shift+`）；行内公式、删除线（Alt+Shift+5）、高亮、上标、下标、注释；超链接（Ctrl+K）、超链接操作›（打开链接、复制链接地址）；图像›（插入图像 Ctrl+Shift+I、插入本地图片…、打开图片位置…、缩放图片›、切换图片语法›、删除图片文件、复制图片到…、重命名或移动图片到…、上传图片、复制/移动所有图片到…、上传所有本地图片、重新加载所有图片、插入本地图片时…›、全局图片设置…）；清除样式（Ctrl+\） |
| 视图 | 显示/隐藏侧边栏（Ctrl+Shift+L）、大纲（Ctrl+Shift+1）、文档列表（Ctrl+Shift+2）、文件树（Ctrl+Shift+3）、搜索（Ctrl+Shift+F）；源代码模式（Ctrl+/）、只读模式、专注模式（F8）、打字机模式（F9）；显示状态栏、工具栏、切换字数统计弹出框；切换全屏（F11）、保持窗口在最前端；实际大小（Ctrl+Shift+0）、放大（Ctrl+Shift+=）、缩小（Ctrl+Shift+-）；在打开的文档间切换（Ctrl+Tab）；开发者工具（Shift+F12） |
| 主题 | 已安装主题列表（运行时生成，当前主题打勾） |
| 帮助 | 新功能…、快速上手、Markdown参考、安装并使用Pandoc、自定义主题、图片使用、数据恢复与版本控制、更多主题…、致谢、更新日志、项目网站、代码仓库、反馈（问题跟踪）、检查更新…、欢迎…、关于 |

> **技术栈适配（[A19](../architecture.zh.md#a19)）**："视图→开发者工具"（Shift+F12）不再打开 Chromium DevTools，而是在启用调试时打开 GPUI 界面检查器（gpui-kit `inspector` 特性）；未启用调试时该项禁用。

> **技术栈适配（[A26](../architecture.zh.md#a26)）**：不提供“视图 → 保持窗口在最前端”，“编辑 → 表情与符号”仅 macOS 提供；GPUI 没有相应 API

macOS版使用原生菜单（含应用菜单和"窗口"菜单），快捷键以Command为Primary；其具体绑定按平台惯例映射。

<a id="shortcut-notes"></a>

### 2.3 快捷键要点

- Primary在Windows/Linux为Ctrl，在macOS为Command；Alt在macOS为Option。
- 易混淆项：删除线为Alt+Shift+5（Ctrl+Shift+X是任务列表）；打印为Alt+Shift+P；界面缩放为Ctrl+Shift+=/−/0（Ctrl+=/−是标题级别）；重做菜单显示Ctrl+Y。
- 非菜单快捷键：表格/代码中的Alt+方向键移动行列；Tab/Shift+Tab在列表中缩进/反缩进；Esc在围栏语言输入处打开补全。
- 表格内普通Enter规则仍按[输入路由与块级编辑规则](editing.zh.md#input-routing-block-level-editing-rules)；Ctrl+Enter总是在当前行之后插入新行。

<a id="custom-shortcuts"></a>

### 2.4 自定义快捷键

Windows/Linux：在高级配置`conf.user.json`的`keyBinding`对象中，以菜单项的英文显示文字为键、加速键字符串为值覆盖默认绑定（例：`"Focus Mode": "Ctrl+Shift+P"`），重启生效；匹配时忽略助记符与省略号。少数非菜单动作（如Move Row Up、Auto Indent Selected Code、Paste as Plain Text）也可按其名称覆盖。不提供冲突检测对话框和快捷键导入导出。macOS通过系统"键盘→应用快捷键"按菜单标题设置。偏好设置"通用→自定义快捷键"只提供说明链接。

> **技术栈适配（[A9](../architecture.zh.md#a9)）**：`keyBinding`覆盖写入 GPUI 按键绑定，并同步到自绘菜单栏与 macOS 原生菜单显示的加速键；键仍为英文菜单文字。

<a id="read-only-unavailable-states"></a>

### 2.5 只读与不可用状态

只读时禁用所有文本和文件修改命令，但允许另存、复制、导出、查找和视图切换。选择不适用时格式命令disabled。

图表、数学或外部转换能力失败时，不影响普通文本编辑。缺少Pandoc时导出/导入相应格式提示安装，而不是把菜单项悄悄删除。

<a id="context-menus"></a>

### 2.6 右键菜单

编辑区右键菜单按上下文组合，自上而下：拼写建议与学习/忽略/取消学习拼写 → 使用搜索引擎搜索（来自`searchService`）→ 编辑 → 剪切/复制/粘贴/删除按钮行 → 复制链接地址/复制Emoji/复制图片内容 → 复制/粘贴为›（Markdown、HTML代码、无主题样式、纯文本、图片、MS Word、MathML、TeX；粘贴为纯文本）→ 代码工具 → 加粗/斜体/代码/链接按钮行 → 引用/有序/无序/任务按钮行 → 减少/增加缩进 → 表格› → 段落›（H1—H6、段落）→ 插入›（图片、脚注、链接引用、水平线、表格、代码块、公式块、目录、YAML、上方/下方段落）→ 删除块 → 检查元素。

> **技术栈适配（[A19](../architecture.zh.md#a19)）**："检查元素"在启用调试时打开 GPUI 界面检查器并定位到当前块，未启用调试时禁用。

图片、视频、链接各有专属菜单组（见[图片操作](rendering.zh.md#image-operations)、[媒体](rendering.zh.md#media)、[链接创建与跟随](rendering.zh.md#creating-following-links)）。块左侧"+"按钮菜单：表格、代码块、公式块、提示块›、水平线、有序/无序/任务列表、源代码模式、在上方/下方插入段落、复制、粘贴、复制/粘贴为›、清除样式、删除块、隐藏工具栏。大纲右键菜单与文件树右键菜单见[大纲视图](workspace.zh.md#outline-view)、[新建、重命名、复制、移动和删除](workspace.zh.md#create-rename-copy-move-delete)。
