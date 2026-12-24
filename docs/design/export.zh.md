# 导出、打印与格式能力

[English](export.md) | 中文

> 本文是 Sumi 产品规格的一部分。规格总览与阅读顺序见[文档索引](../index.zh.md#product-spec)；实现技术栈与设计适配见[系统架构](../architecture.zh.md#design-adaptations)。

<a id="export-printing-format-capabilities"></a>

## 1. 导出、打印与格式能力

<a id="formats-export-profiles"></a>

### 1.1 格式与导出配置

"文件→导出"列出全部导出配置，分两类：

| 类别 | 格式 | 实现 |
|---|---|---|
| 内置（不可删除、改名或移动） | PDF、HTML、HTML（无样式）、图像 | 应用自身渲染 |
| 用户列表（可增删、改名、排序；默认如右） | Word（.docx）、OpenOffice（.odt）、RTF、Epub、LaTeX、MediaWiki、reStructuredText、Textile、OPML | 外部转换器Pandoc（需≥2.0，未安装时提示下载） |

"添加"可从约18种模板新建配置，包括：上述Pandoc格式、PDF（经LaTeX/Pandoc）、Markdown（其他方言：Pandoc Markdown、PHP Markdown Extra、MultiMarkdown、CommonMark、GFM、原始Markdown）、Pandoc原生格式、通用Pandoc（自定义目标格式与扩展名）、自定义命令。

导出菜单底部另有："使用上一次设置导出"（Primary+Shift+E）、"使用上一次设置导出并覆盖"、"导出设置…"。不提供纯文本、语义JSON导出。

全局导出选项：导出文件默认目录（自动/与源文件相同/自定义）、Pandoc路径（自动检测）、导出后打开文件所在位置（默认关闭）。每个配置都有"导出后"动作：打开文件所在位置（继承全局）、打开导出的文件、运行命令（shell命令，可用`${outputPath}`等变量，示例`git add "${outputPath}"`）、显示命令输出。另有"从YAML front matter读取并覆盖导出设置"。

> **技术栈适配（[A7](../architecture.zh.md#a7)）**：内置格式（PDF、HTML、HTML（无样式）、图像）由 Sumi 自身的导出管线生成，不经浏览器打印引擎；Pandoc 格式与自定义命令导出不变。

<a id="export-flow"></a>

### 1.2 导出流程

导出首先结束当前组合输入并提交全部活动编辑表面，然后基于当前内容生成结果；导出期间界面显示进度，失败时显示原因，不修改文档。内置格式由应用渲染；Pandoc格式由应用把文档转换为Pandoc原生格式，以`-f native -s -o ${outputPath} -t <格式>`加用户"额外参数"调用Pandoc。

<a id="profile-fields"></a>

### 1.3 各配置字段

| 配置 | 字段 |
|---|---|
| PDF | 纸张（A5、A4、A3、US Letter、US Legal、Tabloid、自定义宽×高mm；Windows默认A4）、页边距（默认/自定义上下左右，默认16 mm）、导出主题、顶级标题之间分页、页眉、页脚、作者、追加额外HTML内容 |
| HTML | 包含大纲侧栏、导出主题、在`<head>`中追加、在`<body>`中追加 |
| HTML（无样式） | 在`<head>`中追加、在`<body>`中追加 |
| 图像 | 宽度（默认640 px）、质量（自动/中/高/最佳，默认自动）、字号（自定义24 px（默认）或使用主题字号）、导出主题 |
| Word | 参考样式文档（`--reference-doc`）、额外参数 |
| OpenOffice | 模板、额外参数 |
| Epub | 自定义CSS、大纲中的章节级别（1—6，默认3）、额外参数 |
| PDF（LaTeX） | PDF引擎（pdflatex/xelatex等）、模板、作者 |
| Markdown（其他方言） | 方言、硬折行（默认关，130列）、换行符、缩进、仅ASCII、引用式链接、脚注位置、标题风格、webtex |
| 自定义 | 命令、保存对话框类型（无/文件/文件夹）、目标扩展名、导出后显示命令输出/打开位置/打开文件 |

> **技术栈适配（[A7](../architecture.zh.md#a7)）**：PDF 配置的"追加额外HTML内容"由原生 HTML 安全子集渲染器（[A6](../architecture.zh.md#a6)）排入分页布局，不加载浏览器；"导出主题"指 JSON 主题（[A1](../architecture.zh.md#a1)）。Epub 的"自定义CSS"是传给 Pandoc 的输入，保持 CSS 文件。

<a id="html-construction"></a>

### 1.4 HTML构造

导出结构由文档内容生成，不复制编辑界面。去除焦点、展开标记、工具栏、光标、选择和内部状态；标题生成anchor，目录和脚注链接使用同一规则。

代码生成高亮标记，数学按设置输出SVG或LaTeX源码（无样式HTML，见[行内公式](rendering.zh.md#inline-math)），图表输出SVG。带主题HTML包含基础内容样式、所选导出主题，可选附带大纲侧栏；无样式HTML只保留语义元素。追加的head/body内容原样插入。

文档标题优先元数据title，其次文件名去扩展名。字符集为UTF-8。

> **技术栈适配（[A7](../architecture.zh.md#a7)）**：带主题 HTML 中的"基础内容样式"与"所选导出主题"是由 JSON 主题令牌（[A1](../architecture.zh.md#a1)）编译生成的 CSS；无样式 HTML 不含该 CSS。

<a id="resource-handling"></a>

### 1.5 资源处理

导出HTML保留图片原有引用（相对路径相对于导出文件位置可能失效时由用户自行处理）；PDF和图像导出在渲染时加载图片。导出不自动复制附件目录。

<a id="pdf-pagination-layout"></a>

### 1.6 PDF分页与排版

PDF由应用内置的打印渲染生成，文字可搜索，生成标题书签。"顶级标题之间分页"开启时在每个最高级标题前分页。表格、代码块按打印引擎规则分页。主题可通过打印样式控制分页细节。

> **技术栈适配（[A7](../architecture.zh.md#a7)）**："内置的打印渲染"为 Sumi 分页布局，经 `krilla` 写出 PDF（可搜索文字、标题书签、title/author 元信息、纸张、页边距、页眉页脚变量、顶级标题前分页）；"打印引擎规则"指 Sumi 分页布局对表格、代码块的分页规则；主题的"打印样式"由主题 JSON 中的打印令牌替代打印 CSS。

<a id="header-footer-metadata"></a>

### 1.7 页眉页脚与元信息

页眉/页脚为自由文本模板，默认空；变量：`${title}`、`${author}`、`${pageNo}`、`${totalPages}`、`${today}`；预设如"`${title}`""第`${pageNo}`页 / 共`${totalPages}`页"。页眉页脚位于页边距区域，不覆盖正文。PDF元信息title/author来自文件元数据或配置中的作者。

YAML中的导出字段（纸张、页边距、页眉页脚、追加HTML等）仅在"从YAML读取并覆盖导出设置"开启时生效。

<a id="image-export"></a>

### 1.8 图像导出

图像导出把整篇文档渲染为一张长图，宽度与字号按[各配置字段](#profile-fields)配置，质量选项控制像素比例。必须等待图片、数学、图表和字体完成后再截图；取消不留半张文件冒充完成。

> **技术栈适配（[A7](../architecture.zh.md#a7)）**："截图"指把与 PDF 相同的 Sumi 导出布局（单页长图）经 tiny-skia/resvg 光栅化，遵守宽度、质量（像素比例）与字号配置，不截取窗口画面。

<a id="pandoc-conversion-notes"></a>

### 1.9 Pandoc转换说明

Pandoc格式保留标题层级、列表、表格、链接、脚注和图片；转换细节以Pandoc能力为准。Epub按"章节级别"拆分章节。Word可通过参考文档控制样式。普通保存不经过转换，不因导出规则重写原文档。

<a id="printing"></a>

### 1.10 打印

"文件→打印"（Alt+Shift+P）打印当前文档的排版结果，不打印标记/光标/工具栏，使用当前主题的打印样式；纸张、范围、份数由系统打印对话框决定。打印交给操作系统后，应用不能声称纸张已经实际打印完成。

> **技术栈适配（[A7](../architecture.zh.md#a7)）**：打印先生成与 PDF 导出相同的分页 PDF（使用当前主题的打印令牌），再经平台打印服务/系统打印对话框提交；纸张、范围、份数仍由系统打印对话框决定。

> **技术栈适配（[A23](../architecture.zh.md#a23)）**：Sumi 将打印 PDF 交给系统默认 PDF 查看器，由查看器的打印对话框决定打印机、纸张、范围与份数。

<a id="export-write-safety"></a>

### 1.11 导出写入安全

导出失败不能删除已有同名目标。外部转换进程（Pandoc、自定义命令）的输出不代表成功，需检查退出状态并显示错误输出。
