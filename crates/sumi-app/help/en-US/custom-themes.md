# Custom Themes

A theme is a JSON file. Sumi ships five built-in themes — Clean, Midnight, Paper, Folio and Journal — and lists every theme in the **Themes** menu.

## Theme folder

The theme folder is `themes` inside Sumi's user data folder (on Windows `%APPDATA%\Sumi\themes`). Every `<theme-id>.json` in it becomes a menu item.

Built-in themes are overwritten by updates, so do not edit them. Put your changes in override files instead:

- `themes/base.user.json` applies to every theme.
- `themes/<theme-id>.user.json` applies to one theme.

Override files are loaded after the theme and change only what they list.

## Example

```json
{
  // Larger text and a warmer background for the Clean theme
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

Save this as `themes/qingjian.user.json` and restart Sumi or pick the theme again. Comments are allowed. A theme file has `colors` (interface and content colors), `fonts` (`body`, `heading` and `monospace` font lists) and `typography` (sizes, line height and heading styles); look at a built-in theme for the available keys.
