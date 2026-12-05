# 自定义主题

主题是一个 JSON 文件。Sumi 内置五个主题——清简、墨夜、纸页、书卷与轻刊——并在 **主题** 菜单中列出所有主题。

## 主题文件夹

主题文件夹是 Sumi 用户数据文件夹中的 `themes`（Windows 上为 `%APPDATA%\Sumi\themes`）。其中每个 `<主题ID>.json` 都会成为一个菜单项。

内置主题会被更新覆盖，请不要直接修改。请把修改写入覆盖文件：

- `themes/base.user.json` 作用于所有主题。
- `themes/<主题ID>.user.json` 只作用于对应主题。

覆盖文件在主题之后加载，只改变其中列出的项。

## 示例

```json
{
  // 为清简主题使用更大的字号和更暖的背景
  "colors": {
    "background": "#fdfbf7"
  },
  "typography": {
    "rootFontSize": 17,
    "lineHeight": 1.7
  },
  "fonts": {
    "body": ["Georgia", "Times New Roman"]
  }
}
```

将其保存为 `themes/qingjian.user.json`，然后重新启动 Sumi 或再次选择该主题。文件中允许注释。主题文件包含 `colors`（界面与正文颜色）、`fonts`（`body`、`heading` 与 `monospace` 字体列表）和 `typography`（字号、行高与标题样式）；可参考内置主题了解可用的键。
