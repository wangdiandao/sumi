# Markdown Reference

Sumi follows CommonMark and GitHub Flavored Markdown, with a few common extensions.

## Blocks

| Element | Markdown |
| --- | --- |
| Heading | `# Heading 1` … `###### Heading 6` |
| Paragraph | Text separated by a blank line |
| Quote | `> quoted text` |
| Unordered list | `- item` or `* item` |
| Ordered list | `1. item` |
| Task list | `- [ ] to do` / `- [x] done` |
| Code block | A line of three backticks (optionally followed by a language), the code, and a closing line of three backticks |
| Math block | `$$` on its own line, the formula, and a closing `$$` |
| Table | `\| a \| b \|` followed by a `\| --- \| --- \|` row |
| Horizontal rule | `---` |
| Callout | `> [!NOTE]` (also `TIP`, `IMPORTANT`, `WARNING`, `CAUTION`) |
| Footnote | `[^1]` in the text and `[^1]: note` below |
| Table of contents | `[TOC]` |
| Front matter | A `---` YAML block at the top of the file |

## Inline

| Element | Markdown |
| --- | --- |
| Bold | `**bold**` |
| Italic | `*italic*` |
| Strikethrough | `~~text~~` |
| Code | A pair of backticks around the code |
| Link | `[text](https://example.com)` |
| Image | `![alt](path/to/image.png)` |
| Inline math | `$E = mc^2$` |
| Highlight | `==text==` |
| Superscript / subscript | `^sup^` / `~sub~` |
| Underline | `<u>text</u>` |

Some extensions (inline math, highlight, superscript and subscript) can be switched in Preferences under Markdown.
