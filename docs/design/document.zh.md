# 文档模型、Markdown 方言与文件格式

[English](document.md) | 中文

> 本文是 Sumi 产品规格的一部分。规格总览与阅读顺序见[文档索引](../index.zh.md#product-spec)；实现技术栈与设计适配见[系统架构](../architecture.zh.md#design-adaptations)。

<a id="logical-document-model-data-contracts"></a>

## 1. 逻辑文档模型与数据合同

<a id="authoritative-state"></a>

### 1.1 权威状态

权威内容是规范化换行的Markdown文本缓冲区及其提交版本。块树、内联标记、可视结果、大纲、字数、搜索命中都是由该文本派生并与版本绑定的结构。用户编辑操作首先形成文本事务；事务提交时同步更新节点关系和派生失效范围。

视图可以短暂持有输入法组合文本或正在编辑的专用表面文本，但在保存、切换或导出前必须提交。视图结构不能作为唯一持久化文档。

每份文档具有：文档ID、会话世代、修订号、文本缓冲区、块索引、文件属性、编辑状态、磁盘基线和恢复状态。

<a id="core-records"></a>

### 1.2 核心记录

| 记录 | 必需字段 | 约束 |
|---|---|---|
| Document | documentId、epoch、revision、text、roots、nodes、fileInfo、diskBaseline | revision单调递增；epoch在重新装载文档时改变 |
| Block | nodeId、type、parentId、children、textRange、attributes、revision | ID在同一会话中唯一；未变化块保留ID |
| InlineToken | kind、rawRange、contentRange、attributes、children | 区间属于所在叶块；不能超出文档 |
| FileInfo | canonicalPath、encoding、bom、lineEnding、finalNewline、readOnly | 无路径表示未命名文档 |
| DiskBaseline | byteHash、size、modifiedTime、fileIdentity | hash决定内容一致性，时间不能独立证明一致 |
| TextEdit | start、end、replacement | 半开区间；多个edit不得交叉 |
| Selection | surface、anchor、focus、direction、affinity | 所有位置可映射回逻辑文本 |
| ScrollAnchor | nodeId、textOffset、viewportOffset、horizontalOffset | 节点消失后按相邻逻辑位置恢复 |
| Diagnostic | code、severity、range、messageKey、details | 不持有可执行代码 |

ID生成算法可以自由，但必须满足唯一、不可复用和序列化稳定要求；不得把标题文本、文件名或数组序号当永久节点ID。

<a id="block-types"></a>

### 1.3 块类型

必须支持：段落、1—6级标题、引用、提示块、有序列表、无序列表、任务列表、列表项、代码围栏、缩进代码块、表格、表格行、表格单元格、块数学、HTML块、文档元数据、引用定义、脚注定义、水平分隔线、目录、空编辑占位。

列表项、表格行和单元格属于结构子节点。行内类型包括普通文本、强调、加粗、删除线、代码、链接、引用链接、图片、Emoji、行内数学、行内HTML、硬换行、软换行、脚注引用；高亮/上下标根据设置启用。

<a id="document-invariants"></a>

### 1.4 文档不变量

1. 活节点唯一、树无环、根节点有序，父子关系相互一致。
2. 每个节点的文本区间属于当前修订；区间映射不能越界。
3. 临时控件、工具提示、选择装饰和占位图不进入文档文本。
4. 一次文本事务同步更新权威文本、节点图、选择映射、历史和dirty状态。
5. 删除节点后，其异步结果不能重建旧节点。
6. 文档位置转换不得拆分字素簇或surrogate pair。
7. 标记显示/隐藏、主题切换、滚动和焦点移动不产生文档修改。
8. 未提交的组合输入必须被显式处理，不能在切换文件时悄悄丢弃。
9. 实际文件内容与会话文本分别拥有版本，不以一个“已保存”布尔代替完整状态。
10. dirty始终由当前逻辑内容及文件输出属性与最后成功写入快照的等价性决定；修订号不同不能单独判定未保存。保存期间的新编辑若尚未等价于已写快照则保持dirty。

<a id="transaction-contract"></a>

### 1.5 事务合同

事务必须包含事务ID、文档ID、epoch、baseRevision、origin、有序TextEdit集合、反向编辑集合、选择前后状态、滚动前后锚点、时间和合并键。

origin固定为：键入、组合输入、命令、粘贴、拖放、标记文本编辑、窗口同步、恢复、磁盘重载。窗口同步不回发同一事务；恢复和磁盘重载建立清晰历史边界。

提交顺序为：验证基线 → 规范化编辑区间 → 应用文本修改 → 更新解析结构 → 计算选择映射 → 记录历史 → 标记派生失效 → 发布提交事件。任一验证失败则不提交部分结果。

<a id="markdown-language-syntax-rules"></a>

## 2. Markdown 语言与语法规则

<a id="base-dialect"></a>

### 2.1 基础方言

基础语法遵循 CommonMark 0.31.2 的块、内联、转义、实体、列表与链接规则；增加表格、任务列表、删除线和自动链接，再加入本文定义的数学、脚注、目录、提示块和元数据扩展。标准名称在此表示文档语法合同，不限定实现库。

以下显式规则高于基础语法：文件首块元数据、`[toc]`、数学分隔符、提示块、可选高亮/上下标。遇到未启用扩展必须按普通Markdown/文本保留，不删除内容。

<a id="block-parsing-precedence"></a>

### 2.2 块解析优先级

从高到低：已打开的围栏/HTML/数学上下文 → 文件首块元数据 → 代码围栏 → 块数学 → HTML块 → 引用/提示块 → 列表 → ATX标题 → 表格候选 → Setext标题/水平线 → 引用与脚注定义 → 普通段落。

容器递归解析必须遵守所属块边界。围栏和代码块内部不解释列表、公式或HTML。交互捷径只是用户输入转换规则，不改变文件解析的规范。

<a id="paragraphs-line-breaks"></a>

### 2.3 段落和换行

标记文本中的空行分隔段落。即时预览中Enter产生新段落；Shift+Enter产生单个换行（行内软换行，序列化为一个LF）。其他解析器需要行尾两个空格或`<br/>`才显示为换行，已有的两空格、反斜杠硬换行和`<br>`保留原写法。

单换行显示由"空白与换行"设置控制：默认"保留连续空白与单个换行"，即单个换行在编辑区按换行显示；可改为忽略单换行（按空格排版）。"可见的`<br/>`"默认开启。导出/打印时默认同样保留单换行（可在设置中改变）。设置只影响排版与导出，不改变文本。另有"段落首行缩进"（默认关闭）。

<a id="headings-thematic-breaks"></a>

### 2.4 标题与水平线

支持ATX的1—6级标题和Setext一级/二级标题。新命令产生的标题按设置"标题风格"写出：ATX（默认）、带闭合井号的ATX、Setext、可变宽Setext。已有未编辑标题原样保留。标题尾部闭合井号保留但不显示在折叠视图中。Primary+=/Primary+−分别提升/降低当前标题级别。

单行三个或更多合法分隔字符按基础规则形成水平线。文档首行`---`后Enter创建YAML front matter；无结束行时保留编辑状态，不自动吞掉后续正文。

<a id="lists-task-lists"></a>

### 2.5 列表与任务列表

无序标记支持`-`、`+`、`*`；新列表标记由设置"无序列表"决定，默认`-`。有序列表支持点号和右括号，新列表默认`1.`开始；设置"有序列表"可选`1. 2. 3.`（默认）或`1. 1. 1.`。列表编号显示由起始值和序号生成，标记文本保留用户编号。

任务项接受`[ ]`、`[x]`、`[X]`，新任务默认未完成。点击checkbox改变标记并进入历史；不允许只改变视觉状态。菜单提供"任务状态"：切换、标记为完成、标记为未完成。

保存时的列表缩进由设置"保存时的缩进大小"决定：自动（默认，通常为2）、2、3、4、5或Tab；"美化缩进"默认关闭。粘贴和已有文件允许其他有效缩进；Tab/Shift+Tab（或Primary+]/Primary+[）按当前列表容器语义改变层级。

<a id="tables"></a>

### 2.6 表格

表格有一个表头行、一个分隔行和零到多行数据。单元格不支持嵌套块，支持内联样式、链接、代码和行内公式。

分隔行冒号决定左/中/右对齐；没有冒号为默认对齐。单元格中的字面管道须转义；代码/数学内部的管道按所属语法处理。多余列补齐，缺少列补空，不能静默丢弃数据。导出HTML时对齐写为单元格的`text-align`样式。

<a id="code"></a>

### 2.7 代码

支持反引号和波浪号围栏。即时预览不提供缩进代码块的交互创建与专用编辑；文件中已有的缩进代码块按文本保留。新插入命令统一创建反引号围栏。

围栏信息行第一段是语言标识，匹配不区分大小写。语言未知时以纯文本代码显示，不作为解析错误。

<a id="inline-markup"></a>

### 2.8 内联标记

支持`*`/`_`强调、`**`/`__`加粗、`~~`删除线、反引号代码、内联/引用链接（含隐式`[文字][]`）、自动链接（`<URL>`与裸`www.`/URL，可在设置"自动链接"中关闭）、图片、Emoji短码`:name:`、下划线`<u>文字</u>`和HTML注释`<!-- -->`（编辑区隐藏或弱化显示，导出不输出）。新格式化命令分别使用`*`、`**`、`~~`、`<u>`和最短可安全包裹内容的反引号。

可选扩展：`==高亮==`、`~下标~`、`^上标^`，默认关闭。上下标内容必须非空且不跨行；含空格时需转义。扩展关闭时保留为普通文本。

属性语法`{#id .class key=value}`可附加在标题和图片后（如`![](a.png){width=50%}`），作为文本保留并参与导出。

标记配对按语法上下文处理，不使用全局字符串替换。代码span内部不解析其他内联语法。

<a id="links-references-footnotes"></a>

### 2.9 链接、引用和脚注

引用label进行去首尾空白、连续空白折叠为单空格及不区分大小写匹配。重复定义使用第一条，后续定义保留文本。

脚注语法为`[^label]`及`[^label]: 内容`，编号按正文首次引用顺序生成；多次引用共享脚注。未引用脚注保留在文本中。

未定义引用不能变成空字符串；显示原标记。内链目标按[大纲、目录、引用和统计](workspace.zh.md#outline-table-contents-references-statistics)规则生成。"插入→链接引用""插入→脚注"命令分别创建引用定义和脚注。

<a id="math"></a>

### 2.10 数学

块数学使用独占行的`$$`开闭；设置"代码块数学"开启时也接受语言为`math`的围栏。设置"LaTeX分隔符"开启时（默认开启）接受`\(...\)`行内和`\[...\]`块数学。

行内数学需在偏好设置中开启"行内公式"。开启后单`$`分隔符满足：起始符后不是空白，结束符前不是空白，不跨段，结束符后不是十进制数字；被反斜杠转义的美元符不是分隔符。设置"使用旧版行内公式解析"可改为更宽松的兼容规则，默认关闭。

段落内的`$$...$$`按行内数学排版，保留双分隔符；不隐式转换为分立开闭行的display块。

数学内容保存为TeX文本，具体能力与安全范围见[数学公式设计](rendering.zh.md#math-design)。

<a id="table-contents-callouts"></a>

### 2.11 文档目录与提示块

独占一行的`[toc]`大小写不敏感，生成文内目录，写回统一为`[TOC]`。包含H1—H6，显示文字去除可见格式标记但保留文本；目录自身不进入大纲。文内目录没有深度设置。

提示块（GitHub风格Alert，可在设置中开关）使用引用首行独占的`[!NOTE]`、`[!TIP]`、`[!IMPORTANT]`、`[!WARNING]`、`[!CAUTION]`，类型后不得跟其他文字，标题显示本地化默认名。未知类型作为普通引用文本保留。

<a id="file-metadata"></a>

### 2.12 文件元数据

文件开头允许YAML front matter，起止均为独占行`---`。只接受标量、数组和映射，禁止对象构造、自定义执行标签和文件包含。

影响应用的字段：title、author（导出元信息）、[文件级扩展元数据键](#file-level-extension-metadata-keys)定义的图片根路径与图片复制目标键、导出相关字段（纸张、页边距、页眉页脚、追加HTML、导出主题等，仅当"从YAML读取并覆盖导出设置"开启时生效，见[格式与导出配置](export.zh.md#formats-export-profiles)）。"文件设置"窗口还可写入默认代码语言和换行风格。未知字段保留但不触发行为。

解析失败保留原文并继续编辑，不阻止保存。文件字段不能定义或执行外部命令。

<a id="html-syntax"></a>

### 2.13 HTML语法

HTML作为文本始终保留；即时预览与导出分别按[HTML 内容、嵌入与媒体](rendering.zh.md#html-content-embeds-media)的安全规则生成。被禁止的标签以可见原始标记展示，并显示安全诊断，不能静默消失。

<a id="parsing-serialization-text-fidelity"></a>

## 3. 解析、序列化与文本保真

<a id="two-kinds-parsing"></a>

### 3.1 两类解析

首次打开执行全文块解析、内联解析和依赖索引构建。普通编辑执行增量解析：先当前叶块，再扩展到可能受影响的相邻块和父容器。

结构边界受到影响时，最小重解析区域必须覆盖所属列表/引用/表格，直到前后解析状态稳定；不能为追求局部更新错误地保留已失效的容器。

<a id="node-identity-reuse"></a>

### 3.2 节点身份复用

内容未变化且映射区间能够确定的节点保留ID。一个块拆成多个时，包含原块起始内容的第一个块保留原ID；合并时保留最前块ID；被移除ID永久失效。

移动行/列或块是结构命令，移动内容保留逻辑ID。仅修改文本时不得因重新排版生成全新文档ID集合。

<a id="markup-text-visual-text-mapping"></a>

### 3.3 标记文本和可视文本映射

必须提供标记文本位置到可视位置、可视位置到标记文本位置、视图选择到逻辑选择的双向映射。偏移遇到折叠标记时使用affinity决定落在标记前还是后；默认向内容侧吸附。

对HTML entity、组合字符、图片、公式、硬换行和被隐藏delimiter均须显式建模。不能简单把可见字符串长度当标记文本偏移。

<a id="save-rules"></a>

### 3.4 保存规则

未编辑的区间按原文本片段写出，保留围栏字符、列表标记、空行、转义形式和尾随空格。被编辑的语法区域按本规范的新建规则规范化；不得全文重新格式化。

原文件换行风格保留，并可通过"编辑→换行符"在CRLF与LF之间切换当前文档；新文件采用偏好设置"默认换行符"。"文件设置"窗口也可为当前文件指定换行风格。

打开时按BOM/UTF-8判断编码，否则自动检测（检测置信度不足时按UTF-8处理）；"文件→使用编码重新打开"提供自动、UTF-8、UTF-16 LE/BE及约20种传统代码页（Windows-125x、ISO-8859-x、GB2312/GB18030、Big5、Shift_JIS、EUC-JP/KR、KOI8-R等）。已有BOM保留。不能以问号替换无法编码的字符后宣称保存成功。

<a id="final-newline"></a>

### 3.5 最终换行

已打开文件保留其原始"有/无最终换行"属性。"编辑→换行符→保存时插入最终换行"开关控制是否补一个最终换行，默认关闭。空文件保存为0字节；开启时非空文件补且只补一个最终换行，不移除用户已有的额外末尾空行。

<a id="content-ready-barriers"></a>

### 3.6 内容就绪屏障

保存屏障只要求所有编辑表面文本已提交、模型与文本一致，不要求公式/图片完成渲染。导出屏障还要等待所需可视资源。二者必须分开，网络图片失败不能阻止保存本地Markdown文本。

<a id="file-format-language-capability-serialization-contracts"></a>

## 4. 文件格式、语言能力和序列化合同

<a id="file-level-extension-metadata-keys"></a>

### 4.1 文件级扩展元数据键

为保持文档文字的中立命名，应用专有键的固定前缀使用Unicode码点表示：P依次为`U+0074 U+0079 U+0070 U+006F U+0072 U+0061`。这是数据键的精确字符定义，不是可执行表达式。只接受下列精确键，不接受相似后缀，未知字段不当命令。

| 键 | 类型与解释 |
|---|---|
| P + `-root-url` | 字符串路径；作为图片相对路径的解析根；相对值以文档所在目录解析；容器内以容器根解析 |
| P + `-copy-images-to` | 字符串目录模板；插入本地图片时复制到该目录，覆盖全局"插入图片时"设置；字面值`upload`表示使用已配置的上传服务（macOS另接受`ipic`） |
| P + `-export-*` 系列 | 导出相关字段，仅在"从YAML读取并覆盖导出设置"开启时生效 |
| title、author | 导出元信息 |
| 文件设置窗口写入的字段 | 默认代码语言、换行风格、纸张、页边距（含上下左右）、追加head/body内容 |

路径模板支持`${filename}`（文档名，不含扩展名）等变量。未命名文件使用依赖文档目录的规则时，先存入临时位置，保存后再处理。字段解析不扩大文件访问范围，不能开启外部命令。

<a id="directory-archive-containers"></a>

### 4.2 目录与压缩容器

目录容器扩展名`.textbundle`，标准成员为：

```text
Document.textbundle/
  info.json
  text.md
  assets/
    image.png
```

新建容器写入的`info.json`：

```json
{"version":2,"type":"net.daringfireball.markdown","transient":false,"creatorIdentifier":"<应用标识>"}
```

已有`info.json`中的其他键保留。正文成员为`text.md`（或`text.`加受支持Markdown扩展名）。

`.textpack`为ZIP容器：打开时解压到临时目录作为`.textbundle`编辑，保存时重新压缩写回原文件；解压拒绝路径穿越和绝对路径成员。`.textpack`不参与外部修改检测。

保存时自动清理`assets`中已不被正文引用的附件，删除前先备份。

<a id="markdown-dialect-text-positions"></a>

### 4.3 Markdown方言与文本位置

方言以GitHub Flavored Markdown为基础（表格、删除线、任务列表、自动链接），加入本文定义的数学、脚注、目录、提示块、元数据、上下标、高亮、下划线、Emoji和属性扩展。"严格模式"（默认开启）按更严格的规范解析（如标题`#`后必须有空格）。

行内数学（开启后）区分货币：`$5`单独出现不是公式，`$ x$`和`$x $`不是公式，`$x$2`不是公式，`\$x$`不从被转义美元开始。`$x$`以及段落内`$$x$$`均接受为行内数学，后者保留双分隔符但按inline排版；独占行并采用独立开闭行的`$$`才是块数学。

所有文本偏移采用Unicode标量值；CRLF输入先映射为规范LF但记录原换行风格。

<a id="math-capability"></a>

### 4.4 数学能力

数学渲染使用TeX输入、SVG输出，基础包含：标准TeX数学原语、AMS数学环境、textmacros、未定义命令的可见诊断（noundefined）、按需从本地加载扩展（autoload）、xypic交换图语法。physics扩展默认关闭；开启后启用其宏覆盖，设置页提示冲突。编号与引用使用label生成锚点ID；辅助技术读取由TeX源码派生的朗读文本。

> **技术栈适配（A3）**：数学排版由 RaTeX（KaTeX 兼容布局、SVG 输出）替代 MathJax；编号、`\label`/`\ref`/`\eqref`/`\tag`/`\notag`、文档内宏、别名与 physics 宏集由 Sumi 在其上实现。xypic 交换图不受支持：显示可见诊断并保留源码；辅助技术读取由 TeX 源码派生的朗读文本而非生成的 MathML（均为已登记偏差），见[系统架构](../architecture.zh.md#a3)。

必须支持的环境：equation/equation*、align/align*、gather/gather*、multline/multline*、aligned、alignedat、cases、matrix/pmatrix/bmatrix/Bmatrix/vmatrix/Vmatrix、array。所有环境接受label/ref/eqref、tag、notag的适用语义。

宏：支持`newcommand`、`renewcommand`、`def`，在当前文档内依定义顺序生效，不污染其他文档。禁止文件、网络和执行原语。

别名映射：alef与alefsym→`\aleph`，infin→`\infty`，real→`\Re`，reals→`\mathbb{R}`，natnums→`\mathbb{N}`，Complex→`\mathbb{C}`，empty→`\emptyset`，weierp→`\wp`，larr/rarr/harr/uarr/darr分别为`\leftarrow`/`\rightarrow`/`\leftrightarrow`/`\uparrow`/`\downarrow`，另有约80个同类HTML实体风格别名。未知宏显示原命令名和错误，不能静默丢掉。

排版：分数线、根号延伸、上下标、伸缩括号遵循TeX数学布局；不得以普通文本拼接替代。

<a id="diagram-capability-layout-constraints"></a>

### 4.5 图表能力与布局约束

`mermaid`按11.x语法解析与布局（类型见[语法入口与支持集](rendering.zh.md#syntax-entry-points-supported-set)），以严格安全级别运行；流程图direction为TB/TD、BT、LR、RL，默认TB。LR/RL只交换布局主轴，不改变文字方向。同一稳定输入的布局结果不能每次随机变化。

`sequence`语言接受参与者、实/虚箭头、消息和Note，主题simple（默认）或hand。`flow`语言接受`id=>type: label`与`id->id`、条件yes/no分支，type支持start/end/operation/inputoutput/condition/subroutine/parallel。不支持的语法给出错误，不以另一语法猜测。

> **技术栈适配（A4）**：`mermaid` 由 merman（Mermaid 11.x 语法、确定性布局、SVG 输出）解析与布局；`flow` 与 `sequence` 由接受相同语法的原生 Rust 移植实现，hand 主题使用 merman 的手绘（rough）渲染器，见[系统架构](../architecture.zh.md#a4)。

图表的颜色与字体随主题（[图形布局与主题](rendering.zh.md#layout-theme)的主题令牌），不在本规范中固定像素尺寸。

> **技术栈适配（A1）**：原 CSS 变量改为主题 JSON 中的 `diagram.*` 令牌，见[系统架构](../architecture.zh.md#a1)。

<a id="import-mapping"></a>

### 4.6 导入映射

导入通过Pandoc把输入格式转换为Markdown，不修改输入文件。文本样式映射为强调/加粗/删除线，段落样式映射为标题，表格按二维单元格展开；Pandoc无法表达的对象按其转换结果处理。

<a id="export-dialects"></a>

### 4.7 导出方言

"Markdown（其他方言）"导出通过Pandoc生成，方言可选Pandoc Markdown、PHP Markdown Extra、MultiMarkdown、CommonMark、GFM、原始Markdown，并可设置硬折行、换行符、缩进、仅ASCII、引用式链接、脚注位置、标题风格、webtex。普通保存不经过转换。

<a id="settings-storage-migration"></a>

### 4.8 设置存储与迁移

偏好设置保存在应用用户数据目录；高级配置为`conf.user.json`（JSON，允许注释），缺失项回落到`conf.default.json`。应用升级时按版本号执行一次性迁移（如首次安装写入[设置存储](settings.zh.md#settings-storage)所述默认值）。不提供设置的导入/导出功能。
