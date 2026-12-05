# 安装与使用 Pandoc

Sumi 自行导出 HTML、PDF 与图片。其他格式——例如 Word（`.docx`）、OpenDocument、RTF、EPUB、LaTeX 与 reStructuredText——的导出与导入通过 [Pandoc](https://pandoc.org) 完成，Sumi 不内置 Pandoc。

## 安装

1. 从 <https://pandoc.org/installing.html> 下载 Pandoc 2.0 或更新版本。
2. 运行安装程序，或将其解压到任意文件夹。
3. 重新启动 Sumi，使其能在 `PATH` 中找到 `pandoc`。

## 使用

- 导出时选择 Pandoc 格式；Sumi 先转换文档，再以参数方式调用 Pandoc，从不经过 shell。
- 导入会把受支持的文件转换为新的 Markdown 文档。

转换失败时，提示中会包含 Pandoc 自身的错误输出。
