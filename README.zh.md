<h1 align="center">Sumi · 墨</h1>

<p align="center">
  <a href="README.md">English</a> | 中文
</p>

墨（Sumi）是一款高性能、现代、优雅的跨平台即时预览 Markdown 编辑器。你直接编辑排版后的文档：插入点进入某段语法时显示其标记，离开后自动折叠；完整的源代码模式编辑的是同一份文档。墨基于 **Rust** 与 **GPUI**（经由 **GPUI Kit**：`gpui-base` + `gpui-component`）构建，面向 **Windows**、**macOS** 与 **Linux**。

> **状态**：规格与架构阶段。产品规格与锁定的技术栈已成文，实现自 `0.0.1` 开始。按版本号驱动的开发路线见[版本与发布](docs/release.zh.md)。

## 设计目标

- **一份文档，原地编辑。** 权威状态是唯一的规范化 Markdown 文本缓冲区；块树、可视结果、大纲、字数与搜索命中都由它派生并与修订绑定。未编辑的文本按原字节写回。
- **原生且快速。** 一切由 GPUI 在 GPU 上绘制，包括公式（RaTeX）、图表（merman）与安全 HTML；不依赖浏览器运行时，编辑不使用 WebView。普通键入处理 P95 ≤ 16 ms，冷启动 2 秒内可输入。
- **完整的 Markdown。** CommonMark / GFM，外加表格、任务列表、数学、图表、脚注、目录、提示块、YAML front matter 及可选的高亮 / 上下标；支持交互语法转换、完整撤销重做与输入法。
- **工作区与数据安全。** 文件树、文件列表、大纲、查找替换、快速打开、工作区搜索、自动保存、始终开启的草稿备份、外部修改重新载入，以及多窗口同文档同步。
- **导出与主题。** 内置 PDF、HTML、图像导出，基于 Pandoc 的更多格式与打印；五套内置主题与 JSON 用户覆盖、专注与打字机模式、拼写检查。
- **开放且尊重隐私。** 以 Apache-2.0 许可开源，不设试用与许可证激活，不收集使用统计，不上传崩溃报告；联网仅限 GitHub Releases 更新检查、按需下载词典，以及文档自身引用的远程资源。

## 技术栈

| 层次 | 选择 |
| --- | --- |
| 语言 | Rust（edition 2024，工具链由 `rust-toolchain.toml` 锁定） |
| UI 框架 | GPUI，经由 `gpui-kit` 引入（固定匹配的 `gpui-pre` 快照） |
| 控件 | `gpui-component`；自绘表面基于 `gpui-base` |
| Markdown | `pulldown-cmark` + 墨的增量方言层 |
| 公式 / 图表 | RaTeX / merman |
| 导出 | `parley` + `krilla`（PDF）、`resvg` / `tiny-skia`（图像）、Pandoc（可选） |
| 拼写检查 | `spellbook`（兼容 Hunspell 词典） |

完整的技术栈锁定清单与设计适配见[系统架构](docs/architecture.zh.md#tech-stack)。

## 项目文档

- [文档索引](docs/index.zh.md)
- [产品规格](docs/index.zh.md#product-spec)
- [系统架构](docs/architecture.zh.md)
- [开发指南](docs/development.zh.md)
- [版本与发布](docs/release.zh.md)
- [贡献指南](CONTRIBUTING.zh.md)
- [变更日志](CHANGELOG.md)

## 许可证

墨以 [Apache License 2.0](LICENSE) 授权。
