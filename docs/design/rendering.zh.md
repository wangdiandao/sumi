# 渲染管线、公式、图表、HTML 与图片

[English](rendering.md) | 中文

> 本文是 Sumi 产品规格的一部分。规格总览与阅读顺序见[文档索引](../index.zh.md#product-spec)；实现技术栈与设计适配见[系统架构](../architecture.zh.md#design-adaptations)。

<a id="initial-incremental-derived-rendering"></a>

## 1. 初次、增量与派生渲染

<a id="rendering-stages"></a>

### 1.1 渲染阶段

渲染分为五个独立就绪阶段：文本可用、模型有效、基础视图已提交、当前可见区域资源稳定、导出所需全部资源稳定。各阶段必须可单独等待、取消和报告错误。

初次打开顺序为：读取并记录文件属性 → 全文解析 → 创建轻量块视图 → 恢复逻辑选择与滚动 → 初始化可见专用编辑器 → 渲染可见公式/图表/媒体 → 更新大纲与统计。屏外昂贵工作延迟，但用户始终可以立即编辑已经提交的普通文本。

<a id="incremental-flow"></a>

### 1.2 增量流程

每次输入提交后把受影响节点加入 dirty 集合。队列键为文档 ID、epoch、节点 ID 和 scope，scope 分内联、块结构、布局、派生资源。

事务提交前必须完成维持块树不变量所需的最小结构解析；dirty 队列不得成为权威文字或节点关系迟迟未提交的借口。提交后的队列只负责当前修订的内联装饰、布局、可视 patch 和依赖渲染，不再重复生成同一次内容编辑或历史记录。

队列流程固定：取走当前批次 → 过滤过期任务 → 合并同节点 scope → 捕获选择 → 读取已提交标记文本及块图 → 计算派生解析结果和最小视图 patch → 确认 revision 仍有效 → 提交派生状态与视图 → 映射选择 → 调度受影响的资源。若发现需要新的内容规范化或结构转换，必须通过明确的内容事务入口执行，不能在视图刷新中偷偷改文本。

处理中新增的 dirty 任务必须留给下一批，不能在结束时把共享队列整体清空。

<a id="local-update-rules"></a>

### 1.3 局部更新规则

普通叶块文字修改只更新该叶块内必要的文本和标记装饰。未改变块保留视图身份、媒体加载状态、专用编辑器实例和选择锚点。

比较新旧结构时忽略运行期焦点、选择、加载状态和动画属性，但不得忽略文档属性、链接目标、图片路径、数学源文本或任务 checked 状态。

块类型改变时替换最小合法容器，建立旧新文本位置映射，把已消费的标记偏移从选择中扣除。节点拆分、合并、删除必须同步修改大纲和引用依赖。

<a id="unified-scheduling"></a>

### 1.4 统一调度

普通语法装饰队列周期 200 ms，忙碌模式 500 ms；下一次周期在上一批完成后开始。显式命令、Enter 结构转换和保存屏障可以直接请求立即处理，不必等待周期。

布局遵循测量阶段在前、变更阶段在后，同一显示帧最多提交一次布局批次。没有显示帧回调的平台使用 16 ms 回退调度，但最终行为仍以可见帧为准。

<a id="derived-invalidation-scope"></a>

### 1.5 派生失效范围

| 修改 | 必须失效 | 必须保留 |
|---|---|---|
| 普通文本 | 当前叶内联、字数、搜索命中 | 无关块和专用编辑器实例 |
| 标题文本/级别 | 当前块、大纲、目录、锚点 | 其他段落历史 |
| 引用/脚注定义 | 定义及依赖该 key 的引用 | 其他 key |
| 数学宏/编号 | 依赖宏或受后续编号影响的公式 | 原始公式文本、选择 |
| 图表文本/主题 | 对应图表或受主题影响的图表 | 代码文本和历史 |
| 字号/缩放/侧栏宽 | 布局、媒体尺寸、必要重排 | 文档内容和 dirty |
| 文档切换 | 全部旧 epoch 任务 | 已提交的草稿备份 |
| 导出主题 | 导出快照的呈现 | 当前编辑主题和滚动 |

<a id="committing-asynchronous-results"></a>

### 1.6 异步结果提交

每个任务记录 documentId、epoch、nodeId、nodeRevision、themeRevision、rendererKind 和取消 token。完成时必须再次检查全部身份与目标存在性。任何不匹配结果标为 stale 并释放资源，不进入视图。

取消 pending timer 与取消正在运行的工作是两个动作。无法中止底层计算时仍必须阻止其结果提交，并回收可控资源。

<a id="save-export-barriers"></a>

### 1.7 保存与导出屏障

保存屏障等待文本提交和模型一致；最多等待组合输入 2 秒，其余本地提交 5 秒。超时停留文档并给出未完成表面，不保存半成品。

导出和打印先执行与保存相同的文本提交屏障：组合输入最多 2 秒，其余本地表面提交最多 5 秒；失败则中止任务并保留编辑状态。成功后才冻结最新 revision，再开始等待代码样式、数学、图表、图片解码、字体及允许的嵌入资源。资源准备期限从冻结成功后计算，为 30 秒；用户可取消或选择“继续并保留错误占位”，不能无提示遗漏内容。渲染错误和超时都列入导出诊断。

<a id="asynchronous-tasks-caching-rendering-barriers"></a>

## 2. 异步任务、缓存和渲染屏障

<a id="task-states"></a>

### 2.1 任务状态

状态固定为 idle、scheduled、running、ready、error、cancelled、stale。每个节点可同时有一个有效版本任务；旧版本允许继续执行但不允许提交。

任务结果包含身份、状态、呈现对象、诊断、依赖集合、逻辑尺寸和创建资源列表。ready 只能在结果已验证并提交后设置，不能在仅排入 timer 时设置。

<a id="priority-concurrency"></a>

### 2.2 优先级与并发

优先级：活动编辑块 → 可见块 → 可见区预加载块 → 导出快照 → 其他屏外块。用户主动导出后，在不阻塞当前输入的前提下提高导出任务优先级。

昂贵数学/图表任务每文档并发上限 2、全应用上限 4；图像解码并发 4；目录读取并发 8。每个文档批处理连续占用主交互线程不得超过 8 ms，超出则在事务边界让出。

<a id="cache-keys"></a>

### 2.3 缓存键

缓存键必须包含 renderer 类别、规范化输入、方言/宏/选项、字体度量版本、主题 revision 和显示模式。数学编号相关结果还包含编号环境摘要；图片包含规范路径和文件版本。

只含可复用纯呈现结果，不缓存可编辑组件实例跨文档使用。全局呈现缓存预算 64 MiB，按最近使用淘汰；当前活动任务和已显示结果不因缓存淘汰立即消失。

<a id="cancellation-cleanup"></a>

### 2.4 取消与清理

任务所有者负责 timer、idle 回调、子任务、监听器、临时文件和呈现对象。取消必须幂等。每个任务进入终态后 1 秒内释放不再使用的临时资源；进程崩溃遗留的临时资源在下次启动按应用清单清理。

清理只允许操作有清单记录、位于应用管理目录且未被当前 job 引用的文件，不能按猜测路径递归删除。

<a id="error-presentation"></a>

### 2.5 错误呈现

语法错误保留用户输入，并在块旁显示简短诊断和准确文本范围。存在上一成功预览时可以显示该预览，但必须增加“预览未更新”状态；不能让旧结果冒充当前文本。

依赖初始化 5 秒未完成显示加载提示，10 秒失败进入可重试状态。重试最多自动一次，之后只接受用户动作。单节点渲染超时默认 5 秒；宏扩展和嵌入加载有更严格预算时以更严格值为准。

<a id="math-design"></a>

## 3. 数学公式设计

<a id="supported-capabilities"></a>

### 3.1 支持能力

公式输入为 TeX 数学表达式，渲染为 SVG。必须支持分式、根式、上下标、求和/积分、矩阵、cases、aligned、gathered、希腊字母、常用数学符号、字体样式、颜色、标签和引用，以及 AMS 环境、textmacros、xypic 交换图；其他扩展包（如化学式 `\ce`、mathtools、braket、cancel、physics 等）按需从本地加载。physics 宏包默认关闭，开启前提示其会重定义 `\div`、`\Re` 等命令。宏在 TeX 文本中用 `\newcommand` 等定义，在当前文档内生效。

> **技术栈适配（[A3](../architecture.zh.md#a3)）**：数学排版使用 RaTeX（KaTeX 兼容布局，SVG 输出）替代 MathJax；编号、`\label`/`\ref`/`\eqref`/`\tag`/`\notag`、文档级宏、别名表与 physics 宏集由 Sumi 在其上实现，扩展包为随包分发的本地宏集。xypic 交换图不受支持：显示可见诊断并保留源文本（已记录偏差）。

禁止宏访问文件、网络、系统命令和应用对象。单公式输入缓冲上限约 10 KiB（10240 字符），超限时保留文本并显示错误。

数学模块必须在安装后离线可用。"编辑→数学工具→刷新全部公式"重新渲染全文公式。

<a id="inline-math"></a>

### 3.2 行内公式

行内公式按基线排列，默认数学字号与正文一致。光标进入时展开美元标记和 TeX 文本，并在不遮挡当前行的位置显示预览。编辑文本保持文档选择语义，不把渲染矢量中的单个路径当可编辑文字。

双击公式进入其 TeX 范围；方向键可从公式前后跨越。复制菜单提供"复制为 MathML""复制为 TeX"和复制为图片。设置"复制/导出为无样式 HTML 时"选择输出渲染后的 SVG（默认）或 LaTeX 源码。

> **技术栈适配（[A17](../architecture.zh.md#a17)）**：RaTeX 不生成 MathML，"复制为 MathML"由 `pulldown-latex` 对同一 TeX 源独立转换为 MathML；菜单项要求不变。

<a id="block-math"></a>

### 3.3 块公式

块公式居中，宽公式在块内横向滚动。进入编辑时在公式上方显示等宽多行 TeX 输入区，预览保留在下方；块右上角提供编号标签输入（写为 `\tag{}`）。退出编辑后收起输入区。

修改后 100 ms 尾随防抖开始预览。连续输入取消未开始任务；已经运行任务仅当 revision 仍匹配时提交。首次公式依赖未就绪时显示原 TeX 与加载状态，不能显示无说明的空白。

<a id="numbering-references"></a>

### 3.4 编号与引用

默认不自动编号。选项固定为“无”“所有显示公式”“编号环境”，持久化枚举分别为 none、all、ams。“编号环境”仅对 equation、align、gather、multline 等非星号环境编号，独立 `$$` 公式不自动编号；带星号环境和 `notag` 不占自动编号。编号按文档顺序从 1 开始。显式 tag 替代显示编号，不自动消耗序号；同一 label 首次定义生效，重复定义显示诊断。所有模式都允许显式 tag 和 label，ref/eqref 返回对应编号或显式 tag 文本。

引用采用 TeX 中的 label/ref/eqref 语义；修改前方公式、编号模式或标签后，对所有受影响后续公式和引用重新计算。编号位于公式区域右侧，窄窗口中位于公式下方右侧，不覆盖表达式。

<a id="caching-batching"></a>

### 3.5 缓存与批处理

初次可见区最多 8 个公式可同步生成轻量占位或已有缓存结果，昂贵转换遵循任务并发上限。超过 30 个公式的批次启动前让出一次；每处理最多 60 个或连续 8 ms 即让出，以先达到的条件为准。

缓存必须包含 TeX、display 模式、宏环境、编号环境、字号和字体版本。编号变化不能复用仅按文本匹配的旧结果。

<a id="errors-export"></a>

### 3.6 错误和导出

解析失败在对应行列显示诊断；保留上次成功结果时添加“预览未更新”提示。退出编辑不删除错误 TeX，保存 Markdown 永远允许。

导出默认使用矢量数学和可访问文本描述。无法转换的公式在严格导出中阻止完成；用户明确选择容错后，以原 TeX 和错误标识输出，并在导出结果中保留诊断。

> **技术栈适配（[A3](../architecture.zh.md#a3)）**：可访问文本描述由 TeX 源派生，而非由生成的 MathML 提供（已记录偏差）；矢量（SVG）数学与 LaTeX 源码两种导出输出保持不变。

<a id="diagram-design"></a>

## 4. 图表设计

<a id="syntax-entry-points-supported-set"></a>

### 4.1 语法入口与支持集

图表通过代码围栏语言启用，语言标识不区分大小写，需在偏好设置"Markdown→图表"中开启（默认关闭）。支持三类输入：`mermaid` 文本图表、`sequence` 时序描述和 `flow` 流程描述。

`mermaid` 使用 11.x 语法能力，支持 flowchart/graph（含 elk 布局）、sequenceDiagram、classDiagram、stateDiagram/stateDiagram-v2、erDiagram、gantt、pie、journey、gitGraph、requirementDiagram、C4、mindmap、timeline、sankey、quadrantChart、xychart、block、packet、kanban、architecture、radar、treemap 等类型。未识别的图表类型显示错误，不得错误渲染成其他类型。

> **技术栈适配（[A4](../architecture.zh.md#a4)）**：`mermaid` 由 merman 解析与布局（Mermaid 11.x 语法，确定性布局，SVG 输出，手绘风格由其 rough 渲染器提供）替代 mermaid.js；`flow`（flowchart.js）与 `sequence`（js-sequence-diagrams）为 Sumi 的原生 Rust 移植，接受相同语法并提供 simple/hand 主题。

图表功能关闭时，所有上述围栏都作为普通代码块显示和保存；开启功能不改变文档文本。

<a id="editing-preview"></a>

### 4.2 编辑和预览

非焦点图表块显示生成结果；焦点进入时在上方显示代码输入区，预览保留在下方。图表右键菜单可复制、保存为图片或删除。

代码变化后 200 ms 尾随防抖；保存文本不等待图表结果。

<a id="layout-theme"></a>

### 4.3 图形布局与主题

默认图表水平居中，最大宽为正文内容宽；保持纵横比，不裁剪文字。超宽图表在块内水平滚动。

图表外观由当前主题的图表令牌控制：`diagram.mermaidTheme`（mermaid 主题名，原 `--mermaid-theme`）、`diagram.mermaidSequenceNumbers`（时序图自动编号，原 `--mermaid-sequence-numbers`）、`diagram.mermaidFlowchartCurve`（流程图连线曲线，原 `--mermaid-flowchart-curve`）以及甘特图边距等（`diagram.mermaidGantt.*`）；`sequence` 默认 `simple` 主题，主题可用 `diagram.sequenceTheme: hand`（原 `--sequence-theme: hand`）切换为手绘风格。mermaid 以严格安全级别运行。

> **技术栈适配（[A1](../architecture.zh.md#a1)）**：CSS 变量改为 JSON 主题文件中的 `diagram.*` 令牌，可由 `themes/base.user.json` 与 `themes/<theme-id>.user.json` 覆盖，优先级同 [样式优先级](interface.zh.md#style-precedence)；覆盖只改变呈现。

<a id="resource-budget-errors"></a>

### 4.4 资源预算和错误

错误显示在图表块内，保留代码。保留上次成功图时明确 stale；当前行正在输入时等到防抖后显示，不在每个字符中闪烁。

<a id="security-export"></a>

### 4.5 安全与导出

禁止图表内任意脚本、事件 handler 和文件访问；mermaid 严格安全级别下不执行点击回调。

导出使用导出主题生成结果，不能临时修改正在编辑的页面主题。默认导出矢量。

<a id="html-content-embeds-media"></a>

## 5. HTML 内容、嵌入与媒体

<a id="safe-preview-model"></a>

### 5.1 安全预览模型

原始 HTML 文本是文档内容，预览是派生结果。简单内联 HTML（如 `<u>`、`<kbd>`、`<span style="color:red">`、`<br>`、`<img>`、`<a>`）直接在正文中渲染；复杂 HTML 块经净化后在独立的隔离预览区中渲染并自动适配高度。允许基本排版、表格、语义内联、内联 style、图片、音频/视频和 iframe 嵌入；禁止的内容不从文件中删除。HTML 中的样式限制在当前块内，不能影响应用菜单、文件列表或安全提示。

> **技术栈适配（[A6](../architecture.zh.md#a6)）**：原方案的沙箱 iframe（srcdoc）改为原生 GPUI 安全子集渲染器：HTML 在解析时按 [允许标签与属性](#allowed-tags-attributes) 允许清单净化，块内样式只作用于该块的绘制范围。iframe、video、audio 显示占位卡片（来源 URL/标题与"在外部打开"操作），因为 WebView 在 Windows 上无法在 GPUI 场景内被裁剪或被覆盖绘制（已记录偏差）。

<a id="allowed-tags-attributes"></a>

### 5.2 允许标签与属性

允许标签集：p、div、span、br、hr、h1—h6、blockquote、pre、code、em、strong、b、i、del、s、u、sup、sub、mark、kbd、samp、small、ul、ol、li、dl、dt、dd、table、thead、tbody、tfoot、tr、th、td、caption、figure、figcaption、a、img、audio、video、source、track、details、summary、iframe。

允许通用属性：class、id、title、lang、dir、role、style 和 ARIA 属性。媒体允许 src、alt、width、height、controls、poster；链接允许 href/title；表格允许 colspan/rowspan 用于 HTML 块内部显示。媒体与 `<track>` 的相对路径按文档目录解析。

<a id="html-editing"></a>

### 5.3 HTML 编辑

进入编辑显示多行代码表面，预览保留其占位尺寸。修改只更新原始文本和 dirty 状态；输入防抖后重新生成预览。退出时提交当前文本；错误保留原文。

关闭编辑模式、切换文件或删除块时取消该块所有 frame 和媒体监听器。

> **技术栈适配（[A6](../architecture.zh.md#a6)）**：当前版本中，"所有 frame 和媒体监听器"对应该块的渲染任务、远程资源加载与占位卡片订阅，取消规则不变；嵌入播放启用后同样适用于 frame 与媒体监听器。

<a id="iframe-embeds"></a>

### 5.4 iframe 嵌入

用户可直接粘贴网站提供的 iframe 嵌入代码（如视频站点），即时预览中直接加载并按内容自动调整高度。应用生成的本地预览 frame 的父子消息必须验证真实发送者，过期或伪造的测高消息不能修改其他块。

> **技术栈适配（[A6](../architecture.zh.md#a6)）**：本条加载与测高规则在未来版本启用嵌入播放时适用；当前版本粘贴的 iframe 代码原样保存为文档内容，即时预览显示占位卡片（`src` 来源与 `title`，保持已知宽高比），"在外部打开"经用户动作交给系统默认浏览器，不加载远程内容、不运行嵌入脚本。

<a id="media"></a>

### 5.5 媒体

`<video>`/`<audio>` 默认显示 controls，不自动播放；视频右键菜单提供播放/暂停。

图片、视频 poster 和 frame 均保留已知宽高比；加载后以滚动锚点校正，避免插入点跳跃。远程图片在打开文档时直接加载（隐私政策中说明）。

> **技术栈适配（[A6](../architecture.zh.md#a6)）**：controls、不自动播放与播放/暂停菜单在未来版本启用嵌入播放时适用；当前版本 `<video>`/`<audio>` 显示占位卡片（来源与 poster/标题，保持已知宽高比），从不自动播放，"在外部打开"交给系统默认应用。图片照常直接加载。

<a id="images-attachments-uploads"></a>

## 6. 图片、附件和上传

<a id="inserting-images"></a>

### 6.1 图片插入

支持"格式→图像→插入图像"（Primary+Shift+I）、"插入本地图片…"、粘贴位图、拖入本地图片和输入图片链接。

插入行为由偏好设置"插入图片时…"决定，单选：

| 选项 | 行为 |
|---|---|
| 无特殊操作（默认） | 保持原路径引用；粘贴的位图（无原文件）保存到应用用户数据目录下的图片缓存文件夹，命名为 `image-时间戳.png` |
| 复制到当前文件夹（`./`） | 复制到文档所在目录 |
| 复制到 `./assets` 文件夹 | 复制到文档旁 `assets` 目录 |
| 复制到 `./${filename}.assets` 文件夹 | 复制到以文档名命名的资源目录 |
| 上传图片 | 用 [图片上传](#image-upload) 配置的上传服务上传并插入返回的 URL |
| 复制到指定路径 | 用户填写目录模板，默认 `./${filename}` |

附加选项："对本地位置的图片应用上述规则"（默认开启）、"对网络位置的图片应用上述规则"（默认关闭，开启后先下载远程图片）、"优先使用相对路径"（默认关闭）、"为相对路径添加 `./`"（默认关闭，依赖前项）、"插入时自动转义图片 URL"（默认关闭）、"允许根据 YAML 设置自动上传图片"（默认关闭）。未命名文档在需要依赖文档目录的规则下，先存入临时位置，首次保存后再按规则处理。

文件级可以通过 YAML 的图片复制目标键覆盖全局规则（见 [文件级扩展元数据键](document.zh.md#file-level-extension-metadata-keys)），菜单"格式→图像→插入本地图片时…"提供：复制图片到文件夹…、上传、使用图片根路径…，它们写入当前文件的 front matter。

<a id="path-resolution-priority"></a>

### 6.2 路径解析优先级

资源解析顺序：绝对路径/URL → 文件元数据中的图片根路径键（[文件级扩展元数据键](document.zh.md#file-level-extension-metadata-keys)）→ 文档所在目录。工作区根不参与解析，不能悄悄改变现有相对链接含义。

引用中的 URL 编码只解码一次；文件名含空格、#、% 和中文必须保留正确意义。

<a id="image-operations"></a>

### 6.3 图片操作

图片右键菜单及"格式→图像"包括：打开图片位置、在浏览器中打开、复制图片内容、复制到（当前规则目录）、复制图片到…、移动到（当前规则目录）、重命名或移动图片到…、上传图片、缩放图片、切换图片语法（Markdown/HTML）、删除图片、删除图片文件。批量命令：复制所有图片到…、移动所有图片到…、上传所有本地图片、重新加载所有图片；以及"全局图片设置…"（打开偏好设置图片页）。

缩放菜单固定 25/33/50/67/80/100/150/200%，另有按屏幕像素比计算的"智能"缩放。选择后立即把图片转为 HTML 形式并写入 `style="zoom:X%"`；选择 100% 移除该样式。

删除图片只移除引用；"删除图片文件"单独确认后把磁盘文件移入回收站。

<a id="image-task-transactions"></a>

### 6.4 图片任务事务

复制、移动、上传只有在资源成功生成后才提交文档引用变更；I/O 失败恢复原引用，不留下半个新路径。操作成功后一次 Undo 恢复文档引用。

<a id="image-upload"></a>

### 6.5 图片上传

上传默认关闭（"图片上传服务"为"无"）。可选上传服务：

| 平台 | 可选项 |
|---|---|
| Windows/Linux | PicGo-Core（命令行，可由应用一键下载安装）、PicList、自定义命令；PicGo（应用）仅在简体中文界面或已选用时出现 |
| macOS | 另有 iPic、uPic、Picsee、PicGo（应用） |

自定义命令和命令行上传工具以`命令 + 已转义的图片路径列表`方式在 shell 中执行，从标准输出最后几行中提取以 `http(s)://`、`ftp://` 或 `file://` 开头的 URL，按顺序替换对应图片。PicGo/PicList 应用模式通过本机 HTTP 接口提交路径列表；应用未运行时先启动它再重试。

设置页提供"验证图片上传选项"（上传一张测试图片并显示结果）、上传工具下载与说明链接、打开配置文件。首次把本地图片路径交给第三方上传工具前显示确认提示。上传失败保留本地引用并显示命令输出。

<a id="security-boundary-external-commands"></a>

### 6.6 外部命令的安全边界

上传命令、导出后运行的命令和自定义导出命令都由用户在偏好设置中显式填写，文档内容和 front matter 不能创建或修改它们。打开、预览文档时不自动执行任何外部命令。

<a id="creating-following-links"></a>

### 6.7 链接创建与跟随

"格式→超链接"（Primary+K）用当前选择作为可见文字插入链接；在链接内再次执行编辑原目标。"超链接操作"提供打开链接、复制链接地址。

即时预览中普通点击只移动文本选择；Primary+点击跟随链接。所有打开动作必须由用户事件发起，文档渲染和 mouseover 不得自动跟随。

- `#anchor`：按 [标题索引与锚点](workspace.zh.md#heading-index-anchors) 定位当前文档。
- 相对路径或本地文件路径：按文档目录解析；Markdown 文件在应用中打开，其他类型交给系统默认应用。
- `http/https`、`mailto`：交给系统默认浏览器/邮件应用。
