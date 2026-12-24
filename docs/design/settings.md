# Settings, themes, spelling, commands, and shortcuts

English | [中文](settings.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [System architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="settings-theme-management-spell-checking"></a>

## 1. Settings, theme management, and spell checking

<a id="preferences-window"></a>

### 1.1 Preferences window

"File → Preferences" (Primary+,) opens a separate settings window. Layout: group navigation on the left with a search box at the top; on the right, the form of the current group, with labels on the left and controls on the right; in a narrow window labels move above the controls. Navigation order: Files, Editor, Image, Markdown, Export, Appearance, General. Search uses a 100 ms trailing debounce and matches labels, descriptions, and option text case-insensitively; matched items are highlighted for 4000 ms. Some groups note at the top "Some options take effect after restart" (Editor, Markdown).

> **Stack adaptation ([A15](../architecture.md#a15)):** The Preferences window is a GPUI window built from gpui-component (`setting`, form, dialog, and related components), not a web page; groups, field order, and responsive breakpoints ([Responsive breakpoints](interface.md#responsive-breakpoints), [Field order of each Preferences group](interface.md#field-order-each-preferences-group)) are unchanged.

<a id="settings-storage"></a>

### 1.2 Settings storage

Global preferences are stored in the application user data directory; the advanced configuration is at `conf/conf.user.json` (opened with "General → Advanced Settings → Open Advanced Settings" and restored with "Reset Advanced Settings"). Its default template `conf.default.json` contains: `defaultFontFamily` (standard/serif/sansSerif/monospace), `autoHideMenuBar` (false), `searchService` (search engine list for the context menu), `keyBinding` (custom shortcuts, see [Custom shortcuts](#custom-shortcuts)), `monocolorEmoji` (false, Windows only), and `maxFetchCountOnFileList` (500). Changes to the advanced configuration take effect after restart.

> **Stack adaptation ([A2](../architecture.md#a2)):** The original template's `flags` (extra Chromium launch arguments) does not apply to a GPUI application and has been removed; the other keys in `conf.user.json` are unchanged. `autoHideMenuBar` applies to the drawn menu bar of the Classic style ([A9](../architecture.md#a9)).

Written on first installation: CRLF line endings on Windows, keep single line breaks on export, strict mode on, and copy Markdown source as plain text on.

<a id="settings-each-group-interface-order"></a>

### 1.3 Settings in each group (in interface order)

| Group | Settings and defaults |
|---|---|
| Files | On launch (open a new file / restore the last closed folder / restore the last closed files and folder / open a specified folder); Outline: use a collapsible outline in the left panel (off); default file type (.md); Save & Recover: auto save (off), save without asking when switching files in the sidebar (off), "Recover Unsaved Drafts" button; Recent: record recent files and folders (on), Clear button; when dragging in files/folders (folder: open in the application; Markdown file: open; importable file: import); File Tree / File Library: show hidden files (off), file tree display mode (supported files), file library display mode (supported files), custom glob rules |
| Editor | Indent size on save (auto/2/3/4/5/Tab), prettify indentation (off); auto-pair brackets and quotes (on), auto-pair common Markdown syntax (off); enable Emoji autocomplete (on); Live rendering: show source of simple blocks when focused (off); Default copy behavior: copy Markdown source as plain text (on), copy/cut the whole line when nothing is selected (off); default line ending (Windows/Linux: CRLF/LF); spell check (auto-detect language / disabled / a specific language); Typewriter mode: always keep the insertion point in the middle (on), button to turn off typewriter/focus mode |
| Image | When inserting images… (see [Inserting images](rendering.md#inserting-images)) and additional rules; preferred image syntax: prefer relative paths (off), add `./` to relative paths (off), auto-escape image URLs on insert (off); image upload settings (see [Image upload](rendering.md#image-upload)) |
| Markdown | Syntax preferences: strict mode (on), heading style (ATX), unordered list marker (`-`), ordered list (1. 2. 3.); Syntax support: autolinks (on), inline math (off), subscript, superscript, highlight (off), GitHub-style callouts (off), diagrams (off); smart punctuation (see [Auto-pairing and smart punctuation](editing.md#auto-pairing-smart-punctuation)); Code blocks: show line numbers (off), wrap lines (on), use Shift+Tab to auto-indent selected code (off), code indent size (2/3/4/5, default 4), default code language and when to apply it (see [Code editing surface](editing.md#code-editing-surface)); Math: inline math, LaTeX delimiters `\(\)` `\[\]` (on), math in code blocks (` ```math `, off), enable the physics package (off), use the legacy inline math parser (off), auto numbering (none/ams/all, default none), when copying/exporting as HTML without styles (rendered SVG / LaTeX source); Whitespace and line breaks: first-line paragraph indent (off), while editing (visible `<br/>` on; keep consecutive whitespace and single line breaks), on export/print (keep) |
| Export | See [Formats and export profiles](export.md#formats-export-profiles) and [Profile fields](export.md#profile-fields) |
| Appearance | Window style (Classic/Unibody, takes effect after restart); font size (auto / custom 9–24 px); zoom (57%–298%, default 100%), zoom with Ctrl+mouse wheel (off); Status bar: show status bar (on); Word count: reading speed (382 words/minute); Toolbar: show editor toolbar (off); Theme: theme selection, use a separate theme for dark mode (off), open theme folder, get themes |
| General | Language (follow system, about 35 interface languages, takes effect after restart); Updates: Check for Updates button (checks the project's GitHub Releases), automatically check for updates (on), include pre-releases (off); Shortcuts: custom shortcuts (help link); System integration: add/remove the Explorer "New → Markdown" menu item (Windows); Dialogs: reset all dialog warnings; Advanced settings: enable debugging (off), open/reset advanced settings |

<a id="file-settings-window"></a>

### 1.4 File Settings window

The File Settings window writes values for a single file: Document (title, author), Editor (default code language, line ending), Image (image root path, image copy target), PDF (paper, margins, header, footer), PDF/HTML (content appended to head/body). These values are stored in the file's YAML front matter. File fields MUST NOT enable global upload, run commands, or widen file permissions.

> **Stack adaptation ([A15](../architecture.md#a15)):** The File Settings window is built from gpui-component form and dialog components; fields and storage location are unchanged.

<a id="themes-user-styles"></a>

### 1.5 Themes and user styles

A theme is a JSON theme file placed in the user theme folder ("Open Theme Folder"); every `themes/<theme-id>.json` becomes an item in the "Themes" menu; a same-named `themes/<theme-id>.user.json` and the global `themes/base.user.json` are loaded after the theme as user overrides. "Get Themes" opens the theme website. The five built-in themes are overwritten by updates; user changes belong in `*.user.json`.

When "Use a separate theme for dark mode" is on, the application automatically switches to the user-selected dark theme while the system is in dark mode. Themes can control editor widgets through theme tokens (such as the focus-mode dimmed color `focus.blurText` and the diagram theme `diagram.*`; see [Layout and theme](rendering.md#layout-theme) and [Focus Mode](interface.md#focus-mode)).

> **Stack adaptation ([A1](../architecture.md#a1)):** The original design's CSS themes (`<theme name>.css`), user styles `<theme name>.user.css` / `base.user.css`, and CSS variables are replaced by Zed / gpui-component style JSON theme files (UI color tokens plus content typography/layout tokens), JSON user overrides, and theme tokens; the loading order matches the precedence in [Style precedence](interface.md#style-precedence), and user overrides change presentation only.

<a id="spell-checking-dictionaries"></a>

### 1.6 Spell checking and dictionaries

Spell checking checks only natural-language body text, not code, math, URLs, or HTML tags. English (US and UK) dictionaries are built in; dictionaries for other languages are downloaded on demand from a public Hunspell dictionary repository.

With automatic language detection, about 100 characters from the first few blocks of the document are used for language identification, and the dictionary switches only when confidence is high enough; Chinese, Japanese, Hindi, and Thai are checked as English. The spell-status button on the right of the status bar opens the language panel (filter input, language list, entry to global settings).

Misspelled words have a wavy underline in Live Preview and in Source Code Mode. The word whose end the caret touches is still being typed and is not underlined. Checking runs in the background with the timing in [Editing and dedicated rendering](quality.md#editing-dedicated-rendering) and never changes the document.

Right-clicking a misspelled word shows suggestions plus "Learn Spelling" and "Ignore Spelling"; right-clicking a learned word shows "Unlearn Spelling". Choosing a suggestion is one undo step. The user dictionary is stored in the user data directory; ignored words are accepted in all windows until Sumi quits and are not stored.

Selecting a language that is not installed in the language panel downloads its dictionary; the panel shows the download size beforehand, then progress and Cancel. Automatic detection never downloads by itself: when it finds a language without an installed dictionary it keeps the current one, and the panel offers the download. Dictionary files come from a fixed revision of the repository, and a dictionary is installed only after the size and SHA-256 of every file match the values built into Sumi. The selection takes effect once the dictionary is installed; a failed or canceled download leaves the previous selection in place.

> **Stack adaptation ([A8](../architecture.md#a8)):** Spell checking is implemented with the pure-Rust, Hunspell-compatible `spellbook`; English is provided by bundled dictionaries (`.aff`/`.dic`), other languages are downloaded on demand; automatic language identification is implemented by Sumi (e.g. `whatlang`); the user dictionary is maintained by Sumi. All of the behavior above is kept.

<a id="commands-shortcuts-platform-mapping"></a>

## 2. Commands, shortcuts, and platform mapping

<a id="command-registration"></a>

### 2.1 Command registration

Every command has a stable ID, a localized label, a scope, an enabling condition, a checked state, execution input, a history policy, and a shortcut. Menus, the toolbar, and context menus MUST invoke the same command and MUST NOT each implement their own text modification.

Command scopes are application, document, selection, block, file system, and export job. When a dependency is unavailable, a command MAY show a configuration entry but MUST NOT return a false success.

<a id="menu-structure-windows-linux"></a>

### 2.2 Menu structure (Windows/Linux)

In the Classic window style this is the system menu bar; in the Unibody style the menu button in the title area opens the same menu tree. Shortcuts are listed in parentheses (Primary is written as Ctrl).

> **Stack adaptation ([A9](../architecture.md#a9)):** The Windows/Linux Classic style keeps the system title bar, with the menu bar drawn below it by gpui-component `AppMenuBar` (supporting Alt mnemonics and `autoHideMenuBar`); the Unibody title area is gpui-component `TitleBar`; the macOS native application menu is generated from the same command table. The menu tree and shortcuts are unchanged.

| Menu | Items |
|---|---|
| File | New (Ctrl+N), New Window (Ctrl+Shift+N), Open… (Ctrl+O), Open Folder…, Quick Open… (Ctrl+P); Open Recent › (Reopen Closed File Ctrl+Shift+T, recent list, Clear Items); Reopen with Encoding ›; Reload from Disk; Save (Ctrl+S), Save As… (Ctrl+Shift+S), Move To…, Save All…; Properties…, Open File Location…, Reveal in Sidebar, Delete…; Import…; Export › (each export profile, Export with Previous Settings Ctrl+Shift+E, Export and Overwrite with Previous Settings, Export Settings…); Print… (Alt+Shift+P); Preferences… (Ctrl+,); Close (Ctrl+W) |
| Edit | Undo (Ctrl+Z), Redo (Ctrl+Y, Ctrl+Shift+Z also accepted); Cut/Copy/Paste; Copy Image Content, Copy as Plain Text, Copy as Markdown (Ctrl+Shift+C), Copy as HTML Code, Copy without Theme Styling, Paste as Plain Text (Ctrl+Shift+V); Select All (Ctrl+A); Selection › (Paragraph/Block Ctrl+Alt+P, Line/Sentence Ctrl+L, Style Scope Ctrl+E, Word Ctrl+D); Jump To › (Top Ctrl+Home, Selection Ctrl+J, Bottom Ctrl+End, Line Start Home, Line End End; Extend Selection to Top/Bottom/Line Start/Line End); Delete, Delete Range › (Paragraph/Block Ctrl+Alt+Shift+P, Line/Sentence Ctrl+Alt+Shift+L, Style Scope Ctrl+Alt+Shift+E, Word Ctrl+Shift+D); Math Tools › Refresh All Math; Smart Punctuation ›; Line Endings › (CRLF/LF, Insert Final Newline on Save); Whitespace and Line Breaks › (First-Line Paragraph Indent, Visible `<br/>`, Keep Single Line Breaks); Spell Check…; Find and Replace › (Find Ctrl+F, Find Next F3, Find Previous Shift+F3, Replace Ctrl+H); Emoji & Symbols (Win+.) |
| Paragraph | Heading 1–6 (Ctrl+1…6), Paragraph (Ctrl+0), Promote/Demote Heading Level (Ctrl+= / Ctrl+-); Table › (Insert Table Ctrl+T, Insert Row Above/Below (below Ctrl+Enter), Insert Column Left/Right, Move Row Up/Down Alt+↑/↓, Move Column Left/Right Alt+←/→, Delete Row Ctrl+Shift+Backspace, Delete Column, Copy Table, Prettify Source, Delete Table); Math Block (Ctrl+Shift+M), Code Block (Ctrl+Shift+K); Code Tools › (Copy Code Content, Auto Indent Selected Code, Auto Indent All Code); Callout › (Note/Tip/Important/Warning/Caution); Quote (Ctrl+Shift+Q), Ordered List (Ctrl+Shift+[), Unordered List (Ctrl+Shift+]), Task List (Ctrl+Shift+X); Task Status ›; List Indentation › (Indent Ctrl+], Outdent Ctrl+[); Insert Paragraph Above/Below; Link Reference, Footnote, Horizontal Line, Table of Contents, YAML Front Matter |
| Format | Bold (Ctrl+B), Italic (Ctrl+I), Underline (Ctrl+U), Code (Ctrl+Shift+`); Inline Math, Strikethrough (Alt+Shift+5), Highlight, Superscript, Subscript, Comment; Hyperlink (Ctrl+K), Hyperlink Actions › (Open Link, Copy Link Address); Image › (Insert Image Ctrl+Shift+I, Insert Local Images…, Open Image Location…, Zoom Image ›, Switch Image Syntax ›, Delete Image File, Copy Image To…, Rename or Move Image To…, Upload Image, Copy/Move All Images To…, Upload All Local Images, Reload All Images, When Inserting Local Images… ›, Global Image Settings…); Clear Format (Ctrl+\) |
| View | Show/Hide Sidebar (Ctrl+Shift+L), Outline (Ctrl+Shift+1), Document List (Ctrl+Shift+2), File Tree (Ctrl+Shift+3), Search (Ctrl+Shift+F); Source Code Mode (Ctrl+/), Read-Only Mode, Focus Mode (F8), Typewriter Mode (F9); Show Status Bar, Toolbar, Toggle Word Count Popover; Toggle Full Screen (F11), Always on Top; Actual Size (Ctrl+Shift+0), Zoom In (Ctrl+Shift+=), Zoom Out (Ctrl+Shift+-); Switch Between Open Documents (Ctrl+Tab); Developer Tools (Shift+F12) |
| Themes | List of installed themes (generated at runtime, current theme checked) |
| Help | What's New…, Quick Start, Markdown Reference, Install and Use Pandoc, Custom Themes, Use Images, Data Recovery and Version Control, More Themes…, Credits, Changelog, Project Website, Source Repository, Feedback (issue tracker), Check for Updates…, Welcome…, About |

> **Stack adaptation ([A19](../architecture.md#a19)):** "View → Developer Tools" (Shift+F12) no longer opens Chromium DevTools; when debugging is enabled it opens the GPUI interface inspector (gpui-kit `inspector` feature), and the item is disabled otherwise.

> **Stack adaptation ([A26](../architecture.md#a26)):** "View → Always on Top" is not provided, and "Edit → Emoji & Symbols" is provided on macOS only; GPUI has no API for them

The macOS version uses the native menu (including the application menu and the "Window" menu), with Command as Primary; its specific bindings are mapped by platform convention.

<a id="shortcut-notes"></a>

### 2.3 Shortcut notes

- Primary is Ctrl on Windows/Linux and Command on macOS; Alt is Option on macOS.
- Easily confused items: Strikethrough is Alt+Shift+5 (Ctrl+Shift+X is Task List); Print is Alt+Shift+P; interface zoom is Ctrl+Shift+=/−/0 (Ctrl+=/− is heading level); the Redo menu shows Ctrl+Y.
- Non-menu shortcuts: Alt+arrow keys move rows/columns in tables/code; Tab/Shift+Tab indent/outdent in lists; Esc opens completion in the fence language input.
- Inside a table, the normal Enter rules still follow [Input routing and block-level editing rules](editing.md#input-routing-block-level-editing-rules); Ctrl+Enter always inserts a new row after the current row.

<a id="custom-shortcuts"></a>

### 2.4 Custom shortcuts

Windows/Linux: in the `keyBinding` object of the advanced configuration `conf.user.json`, the English display text of a menu item is the key and an accelerator string is the value, overriding the default binding (example: `"Focus Mode": "Ctrl+Shift+P"`); takes effect after restart; mnemonics and ellipses are ignored when matching. A few non-menu actions (such as Move Row Up, Auto Indent Selected Code, Paste as Plain Text) can also be overridden by name. No conflict-detection dialog and no shortcut import/export are provided. On macOS, shortcuts are set by menu title through the system "Keyboard → App Shortcuts". Preferences "General → Custom Shortcuts" only provides a help link.

> **Stack adaptation ([A9](../architecture.md#a9)):** `keyBinding` overrides are written to GPUI key bindings and reflected in the accelerators shown by the drawn menu bar and the macOS native menu; keys remain the English menu text.

<a id="read-only-unavailable-states"></a>

### 2.5 Read-only and unavailable states

In read-only mode all text- and file-modifying commands are disabled, but Save As, copy, export, find, and view switching remain allowed. Format commands are disabled when the selection does not apply.

Failures of diagram, math, or external conversion capabilities do not affect normal text editing. When Pandoc is missing, exporting/importing the corresponding formats prompts installation instead of silently removing the menu items.

<a id="context-menus"></a>

### 2.6 Context menus

The editing-area context menu is assembled from context, top to bottom: spelling suggestions and Learn/Ignore/Unlearn Spelling → Search with search engine (from `searchService`) → Edit → Cut/Copy/Paste/Delete button row → Copy Link Address / Copy Emoji / Copy Image Content → Copy/Paste As › (Markdown, HTML Code, Without Theme Styling, Plain Text, Image, MS Word, MathML, TeX; Paste as Plain Text) → Code Tools → Bold/Italic/Code/Link button row → Quote/Ordered/Unordered/Task button row → Outdent/Indent → Table › → Paragraph › (H1–H6, Paragraph) → Insert › (Image, Footnote, Link Reference, Horizontal Line, Table, Code Block, Math Block, Table of Contents, YAML, Paragraph Above/Below) → Delete Block → Inspect Element.

> **Stack adaptation ([A19](../architecture.md#a19)):** "Inspect Element" opens the GPUI interface inspector focused on the current block when debugging is enabled, and is disabled otherwise.

Images, videos, and links each have a dedicated menu group (see [Image operations](rendering.md#image-operations), [Media](rendering.md#media), [Creating and following links](rendering.md#creating-following-links)). The menu of the "+" button at the left of a block: Table, Code Block, Math Block, Callout ›, Horizontal Line, Ordered/Unordered/Task List, Source Code Mode, Insert Paragraph Above/Below, Copy, Paste, Copy/Paste As ›, Clear Format, Delete Block, Hide Toolbar. The outline context menu and the file tree context menu are in [Outline view](workspace.md#outline-view) and [Create, rename, copy, move, and delete](workspace.md#create-rename-copy-move-delete).
