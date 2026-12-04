# 墨（Sumi）贡献指南

[English](CONTRIBUTING.md) | 中文

## Issue 与 PR

- 提交前先搜索现有 Issue 和 PR。缺陷报告须包含最小复现（示例文档与确切的键鼠操作序列）、操作系统与版本、显示缩放、相关时的输入法，以及预期与实际行为。若行为已被[验收规格](docs/design/acceptance.zh.md)中的验收 ID 或向量覆盖，请注明。
- 功能提议须说明具体的写作或编辑场景，并指出其在[产品规格](docs/index.zh.md#product-spec)中的位置；规格之外的行为须先提出规格变更。
- 从最新 `main` 创建分支，使用 `<类型>/<简短主题>` 命名（如 `feat/live-preview-enter`、`fix/crlf-roundtrip`、`docs/rendering-spec`）。每个 PR 只聚焦一个问题并关联对应 Issue。详见[分支命名约定](docs/development.zh.md#contribution-workflow-and-branch-naming)。

## 范围与规格合规

- [产品规格](docs/index.zh.md#product-spec)是验收依据：其中的“必须 / 禁止 / 允许”、默认值、时序、布局与数据合同不得在代码中被静默放宽或“优化”。需要改变行为时，在同一 PR 中更新中英双语规格文档并说明对用户可见的影响。
- 遵守[系统架构边界](docs/architecture.zh.md)：
  - 严禁在 `sumi-editor` 与 `sumi-app` 以外的 crate 中引入任何 GPUI 或 UI 依赖。
  - GPUI 栈只经由 `gpui-kit` 引入；界面控件使用 `gpui-component` 构建。
  - `sumi-app` 保持功能切片结构（`shell` + `features/*`）；每个功能只有一个业务入口，所有文本修改经过事务。
- 技术栈无法原样实现规格机制时，在[设计适配](docs/architecture.zh.md#design-adaptations)表中提出新条目，而不是在代码中自行偏离。
- 墨不接受试用、许可证激活、使用统计、崩溃上报或其他向项目方服务器发送数据的功能。

## PR 评审与合并

- 遵守[编码规范](docs/development.zh.md#coding-conventions)与[测试规范](docs/development.zh.md#testing-conventions)。贡献者须对所提交代码负责，包括对 AI 辅助编写的代码进行审查与验证。
- 若改动影响设置存储、文件级元数据、容器格式或其他兼容性合同，须在[变更日志](CHANGELOG.md)中记录兼容性影响与迁移路径。
- 在 PR 说明中记录可复现的验证命令、目标平台与结果，并列出覆盖的验收 ID 或向量；涉及界面视觉改动时附截图或录屏，涉及输入法、原生对话框或打印时注明真机检查结果。
- 面向用户的变更在合并前写入 [CHANGELOG.md](CHANGELOG.md) 的 `Unreleased` 下；纯文档改动不写入变更日志，详见[变更日志规则](docs/release.zh.md#changelog)。
- PR 经维护者批准、所有评审意见解决且最新提交通过全部必选 CI 检查后合并。

## 向上游提交 Issue 与贡献

超出墨职责范围的问题，应直接向对应上游项目提交 Issue 或修复：

- 样式化控件、主题、菜单、标题栏与代码编辑器组件归属 GPUI Kit 的 [`gpui-component`](https://github.com/longbridge/gpui-kit)；焦点、键盘导航、文本输入宿主、输入法与无障碍设施归属 `gpui-base`。
- 窗口、GPU 渲染、文字排版与平台事件归属 Zed 的 GPUI。
- TeX 排版归属 RaTeX；Mermaid 解析与布局归属 merman；PDF 写出归属 `krilla`；Hunspell 兼容拼写检查归属 `spellbook`；CommonMark / GFM 词法归属 `pulldown-cmark`。

当上游缺陷影响墨时，在本地跟踪 Issue 中关联上游 Issue 或 PR，并记录临时绕过方案及其移除条件。详见[上游贡献](docs/development.zh.md#upstream-contributions)。
