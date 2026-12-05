# Export, printing, and format capabilities

English | [中文](export.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [System architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="export-printing-format-capabilities"></a>

## 1. Export, printing, and format capabilities

<a id="formats-export-profiles"></a>

### 1.1 Formats and export profiles

"File → Export" lists every export profile, in two categories:

| Category | Formats | Implementation |
|---|---|---|
| Built-in (cannot be deleted, renamed, or moved) | PDF, HTML, HTML (without styles), Image | Rendered by the application itself |
| User list (can be added, removed, renamed, and reordered; defaults as shown) | Word (.docx), OpenOffice (.odt), RTF, Epub, LaTeX, MediaWiki, reStructuredText, Textile, OPML | External converter Pandoc (requires ≥ 2.0; prompts to download when not installed) |

"Add" creates a profile from about 18 templates, including: the Pandoc formats above, PDF (via LaTeX/Pandoc), Markdown (other dialects: Pandoc Markdown, PHP Markdown Extra, MultiMarkdown, CommonMark, GFM, original Markdown), Pandoc native format, generic Pandoc (custom target format and extension), and custom command.

The bottom of the Export menu also has: "Export with Previous Settings" (Primary+Shift+E), "Export and Overwrite with Previous Settings", and "Export Settings…". No plain-text or semantic JSON export is provided.

Global export options: default directory for exported files (automatic / same as the source file / custom), Pandoc path (auto-detected), and open the file location after export (off by default). Every profile has an "After export" action: open the file location (inherits the global option), open the exported file, run a command (a shell command that may use variables such as `${outputPath}`; example `git add "${outputPath}"`), and show the command output. There is also "Read and override export settings from YAML front matter".

> **Stack adaptation ([A7](../architecture.md#a7)):** The built-in formats (PDF, HTML, HTML (without styles), Image) are produced by Sumi's own export pipeline, not a browser print engine; Pandoc formats and custom-command export are unchanged.

<a id="export-flow"></a>

### 1.2 Export flow

Export first ends the current composition input and commits all active editing surfaces, then produces the result from the current content; the interface shows progress during export and the reason on failure, and the document is not modified. Built-in formats are rendered by the application; for Pandoc formats the application converts the document to Pandoc's native format and invokes Pandoc with `-f native -s -o ${outputPath} -t <format>` plus the user's "Extra arguments".

<a id="profile-fields"></a>

### 1.3 Profile fields

| Profile | Fields |
|---|---|
| PDF | Paper (A5, A4, A3, US Letter, US Legal, Tabloid, custom width × height in mm; A4 by default on Windows), margins (default / custom top, bottom, left, right; default 16 mm), export theme, page break between top-level headings, header, footer, author, append extra HTML content |
| HTML | Include outline sidebar, export theme, append to `<head>`, append to `<body>` |
| HTML (without styles) | Append to `<head>`, append to `<body>` |
| Image | Width (default 640 px), quality (automatic / medium / high / best; default automatic), font size (custom 24 px (default) or use the theme font size), export theme |
| Word | Reference style document (`--reference-doc`), extra arguments |
| OpenOffice | Template, extra arguments |
| Epub | Custom CSS, chapter level in the outline (1–6, default 3), extra arguments |
| PDF (LaTeX) | PDF engine (pdflatex/xelatex, etc.), template, author |
| Markdown (other dialects) | Dialect, hard wrap (off by default, 130 columns), line ending, indentation, ASCII only, reference-style links, footnote position, heading style, webtex |
| Custom | Command, save dialog type (none / file / folder), target extension, after export show command output / open location / open file |

> **Stack adaptation ([A7](../architecture.md#a7)):** The PDF profile's "append extra HTML content" is laid out into the paged layout by the native HTML safe-subset renderer ([A6](../architecture.md#a6)) without loading a browser; "export theme" refers to a JSON theme ([A1](../architecture.md#a1)). Epub's "Custom CSS" is an input passed to Pandoc and remains a CSS file.

<a id="html-construction"></a>

### 1.4 HTML construction

The export structure is generated from document content and does not copy the editing interface. Focus, expanded markup, toolbars, the caret, the selection, and internal state are removed; headings generate anchors, and table-of-contents and footnote links use the same rule.

Code generates highlighting markup, math outputs SVG or LaTeX source according to the setting (HTML without styles, see [Inline math](rendering.md#inline-math)), and diagrams output SVG. Themed HTML includes the base content styles and the selected export theme, optionally with an outline sidebar; HTML without styles keeps only semantic elements. Appended head/body content is inserted verbatim.

The document title prefers the metadata `title`, then the file name without its extension. The character set is UTF-8.

> **Stack adaptation ([A7](../architecture.md#a7)):** In themed HTML, the "base content styles" and the "selected export theme" are CSS compiled from JSON theme tokens ([A1](../architecture.md#a1)); HTML without styles does not include that CSS.

<a id="resource-handling"></a>

### 1.5 Resource handling

HTML export keeps the original image references (when relative paths may break relative to the exported file's location, the user handles it); PDF and image export load images while rendering. Export does not copy attachment directories automatically.

<a id="pdf-pagination-layout"></a>

### 1.6 PDF pagination and layout

PDF is generated by the application's built-in print rendering; text is searchable and heading bookmarks are generated. When "Page break between top-level headings" is on, a page break is inserted before every highest-level heading. Tables and code blocks are paginated by the print engine's rules. Themes can control pagination details through print styles.

> **Stack adaptation ([A7](../architecture.md#a7)):** The "built-in print rendering" is Sumi's paged layout, written to PDF by `krilla` (searchable text, heading bookmarks, title/author metadata, paper sizes, margins, header/footer variables, page breaks before top-level headings); the "print engine's rules" are the pagination rules of Sumi's paged layout for tables and code blocks; a theme's "print styles" are replaced by print tokens in the theme JSON instead of print CSS.

<a id="header-footer-metadata"></a>

### 1.7 Header, footer, and metadata

Header and footer are free-text templates, empty by default; variables: `${title}`, `${author}`, `${pageNo}`, `${totalPages}`, `${today}`; presets such as "`${title}`" and "Page `${pageNo}` / `${totalPages}`". Header and footer sit in the margin area and do not cover the body. PDF metadata title/author come from the file metadata or the author in the profile.

Export fields in YAML (paper, margins, header/footer, appended HTML, etc.) take effect only when "Read and override export settings from YAML front matter" is on.

<a id="image-export"></a>

### 1.8 Image export

Image export renders the whole document as one long image, with width and font size configured per [Profile fields](#profile-fields); the quality option controls the pixel ratio. It MUST wait for images, math, diagrams, and fonts to finish before capturing; cancellation MUST NOT leave a half-written file posing as a completed export.

> **Stack adaptation ([A7](../architecture.md#a7)):** "Capturing" means rasterizing the same Sumi export layout used for PDF (as a single long page) with tiny-skia/resvg, honoring the width, quality (pixel ratio), and font-size settings; it does not capture the window.

<a id="pandoc-conversion-notes"></a>

### 1.9 Pandoc conversion notes

Pandoc formats keep heading levels, lists, tables, links, footnotes, and images; conversion details follow Pandoc's capabilities. Epub splits chapters by "chapter level". Word can control styles through a reference document. Normal saving never goes through conversion, and the original document is never rewritten by export rules.

<a id="printing"></a>

### 1.10 Printing

"File → Print" (Alt+Shift+P) prints the typeset result of the current document, without markup, caret, or toolbars, using the current theme's print styles; paper, range, and copies are decided by the system print dialog. Once printing is handed to the operating system, the application MUST NOT claim that the paper has actually been printed.

> **Stack adaptation ([A7](../architecture.md#a7)):** Printing first generates the same paged PDF as PDF export (using the current theme's print tokens), then submits it through the platform print service / system print dialog; paper, range, and copies are still decided by the system print dialog.

> **Stack adaptation ([A23](../architecture.md#a23)):** Sumi hands the print PDF to the system default PDF viewer, and the viewer's print dialog decides printer, paper, range, and copies.

<a id="export-write-safety"></a>

### 1.11 Export write safety

A failed export MUST NOT delete an existing target with the same name. The output of an external conversion process (Pandoc, custom command) does not by itself mean success; the exit status MUST be checked and error output shown.
