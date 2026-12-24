# Interface layout, visuals, and display modes

English | [中文](interface.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [system architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="main-window-region-layout"></a>

## 1. Main window and region layout

This chapter and [Visual system, themes, and responsive rules](#visual-system-themes-responsive-rules), [Menus, popovers, dialogs, and notifications](#menus-popovers-dialogs-notifications), and [Component layout and state contract](#component-layout-state-contract) describe layout only: region composition, ordering, alignment, visibility conditions, breakpoints, and layering. Pixel-level details (color values, shadows, corner radii, icon geometry, per-item spacing) are outside the specification and are decided by the base styles and themes; the few dimensions retained only serve to explain region division and breakpoints.

<a id="region-composition"></a>

### 1.1 Region composition

```text
┌─────────┬──────────────────────────────────────────┐
│         │ Title area (Unibody window style only)    │
│         ├──────────────────────────────────────────┤
│ Sidebar │ [Find/replace bar · notification banner] │
│ (opt.,  │ (overlays the top edge of the body)      │
│ full    │                                          │
│ window  │  Content viewport (the only vertical     │
│ height) │  scroll region for the body)             │
│         │          ┌──────────────┐                 │
│ Tab     │          │ Content box  │ [Floating       │
│ area    │          │ (centered)   │  outline]       │
│ Content │          └──────────────┘                 │
│ panel   │       [Editor toolbar (optional, floating)]│
│ Bottom  ├──────────────────────────────────────────┤
│ bar     │ Status bar (docked or floating)          │
└─────────┴──────────────────────────────────────────┘
```

- The window is split horizontally into two columns: an optional sidebar on the left (full window height), and on the right a "title area — content viewport — status bar" column.
- The contents of the content viewport are mutually exclusive: Live Preview, Source Code Mode, read-only code preview, or the "file too large" notice page.
- Overlays (not part of document content): find bar, notification banner, save-failure banner, zoom indicator, Quick Open, floating outline, editor toolbar, context menu, autocompletion, popovers of all kinds, File Menu Panel (Unibody style), modal dialogs, tooltips.
- Only the content viewport scrolls the body vertically; sidebar panels, search results, and settings content each scroll independently.

<a id="window-style-title-area"></a>

### 1.2 Window style and title area

| Style | Structure |
|---|---|
| Classic (default) | Native system title bar + menu bar (the advanced configuration `autoHideMenuBar` can make it appear on Alt); no custom-drawn title area |
| Unibody | System title bar hidden; the top of the right column is a custom-drawn title area: at the left end a menu button (opens the File Menu Panel / menu tree) → title text (single line, ellipsized); at the right end window buttons: Minimize → Maximize/Restore (an "unpin" button is shown when always-on-top) → Close |

> **Stack adaptation (A9):** In the Classic style the menu bar is drawn with gpui-component `AppMenuBar` below the native system title bar, with Alt mnemonics; when `autoHideMenuBar` is on it appears on Alt. macOS uses a native app menu built from the same command table. The Unibody custom-drawn title area uses gpui-component `TitleBar`. See [system architecture · A9](../architecture.md#a9).

> **Stack adaptation (A26):** There is no always-on-top, so the "unpin" button is never shown. See [system architecture · A26](../architecture.md#a26).

- In the Unibody style the title area sits to the right of the sidebar and above the body, and does not span the sidebar; the top of the sidebar reserves the same height so the sidebar tab area aligns with the bottom edge of the title area.
- The title text is "file name - app name"; untitled documents show "Untitled"; when unsaved a marker is shown after the file name (`*` in the custom-drawn title area, `•` in the system title bar).
- Double-clicking empty title-area space toggles maximize; dragging empty space moves the window. In full screen the title area is hidden and reappears when the pointer moves to the top.
- When the window width is ≤590, the title area and status bar start at the window's left edge (no longer yielding the sidebar width).

<a id="content-viewport-boundary-rules"></a>

### 1.3 Content viewport boundary rules

- Left boundary: the sidebar's right edge when the sidebar is open, otherwise the window's left edge. Right boundary: the window's right edge.
- Top boundary: the window top in the Classic style; the bottom edge of the title area in the Unibody style.
- Bottom boundary: the top edge of the status bar when it is "docked"; the window bottom when it is "floating" or hidden.
- Status-bar floating condition: no sidebar and W≥1000, or sidebar open and W≥1270. When floating, its background is transparent and it sits on the right, avoiding the scrollbar; otherwise it is opaque and occupies the bottom of the content viewport.
- The find bar overlays the top edge of the content viewport; while the find bar is shown, the body content shifts down one step as a whole, and one more step in replace mode, so the insertion point is not covered. Regular notifications shift it down in the same way.
- The content box is horizontally centered in the content viewport; its width is the smaller of "available width" and "theme maximum width"; theme padding is included in the content box.

> **Stack adaptation (A9):** In the Classic style the top boundary of the content viewport is the bottom edge of the drawn menu bar (below the system title bar).

<a id="sidebar"></a>

### 1.4 Sidebar

- Default width 270 px; when the window width is ≤1000 the default is the narrow width of 240 px. The width is saved after the user drags it.
- The right edge is the resize handle: while dragging a dashed position guide is shown, and releasing commits once; the width is limited to between 160 px and `W−220`; releasing near the window's left edge (x<100) closes the sidebar.
- Vertical structure:

| Region | Content and arrangement |
|---|---|
| Tab area | Two tabs, "Files" and "Outline", horizontally centered; the current tab is bold and underlined; when entering search the tabs become "Files (back)" and "Search". On Windows the tab area has no search icon |
| Content panel | Files page: file tree or file list; Outline page: heading tree indented by level (a filter input can be enabled); Search page: query input + case/whole-word/regex toggles, with results grouped by file below (showing hit counts) |
| Bottom bar | Left: button to pin/unpin the outline to the sidebar (Outline page only); center: current folder name, clicking opens a menu (New File, Search, Reveal in File Explorer, Open Folder, Refresh, Sort by: folders first / natural / name / modified date / created date); right: tree/list view toggle, New File (rightmost) |

- The bottom bar takes up space only in the file tree view; on other pages it is normally hidden and appears when the pointer moves into the bottom of the sidebar.
- When the sidebar has no open folder, the Files page shows an "Open Folder" entry.
- Opening the File Menu Panel or entering Source Code Mode temporarily hides the sidebar, and it is restored on exit.
- Responsive: when the window width is <540, the last sidebar tab is not restored at launch; when the window width is ≤500 an open sidebar is hidden. The sidebar never becomes an overlay drawer.

<a id="file-tree-file-list"></a>

### 1.5 File tree and file list

- File tree: each row is "indentation (by level) → disclosure arrow (directories only) → file-type icon → name"; the current document's row is distinguished by background and a left marker, and keyboard focus uses a separate focus ring; folders can be expanded/collapsed; for the context menu see [Create, rename, copy, move, and delete](workspace.md#create-rename-copy-move-delete).
- File list (article view): shows all supported files in the workspace flat, each item on three lines: file name (bold) → content excerpt (at most two lines) → modified time; when the window is tall (H≥1000) the row spacing increases.
- View switching: the bottom-bar button, the context menu, or Primary+Shift+2/3.

<a id="body-scrollbars"></a>

### 1.6 Body and scrollbars

- The content box's maximum width and padding are decided by the theme ([Five built-in themes](#five-built-themes)) and centered within the available width; even the first empty document keeps a visible insertion point.
- When the window width is ≤500, the body's left and right padding narrows.
- Oversized tables, code, math, and diagrams scroll horizontally within their own blocks and do not widen the window.
- The system scrollbar sits at the right edge of the content viewport; a floating status bar yields the scrollbar position on its right.

> **Stack adaptation (A9):** Scrollbars are drawn by GPUI (gpui-component scroll) in the same position as system scrollbars: at the right edge of the content viewport, with a floating status bar yielding its position on the right. See [system architecture · A9](../architecture.md#a9).

<a id="status-bar"></a>

### 1.7 Status bar

- Left side (left to right): sidebar toggle → "More" button. When the pointer hovers the status bar, "More" expands into three toggles: Source Code Mode, Focus Mode, Typewriter Mode; enabled mode buttons and the "More" button are marked with the accent color.
- Right side (right to left): word count (rightmost) → spell-check status (normally hidden, shown on hover or when the spelling state changes).
- The word-count popover is anchored above the right end of the status bar, with content per [Word and character statistics](workspace.md#word-character-statistics); the spelling popover is anchored above the spelling button and contains a filter box, a language list, and an entry to the global settings.
- In Source Code Mode the word count, spelling, and sidebar toggle are hidden, and the Source Code Mode toggle carries a text label as the exit entry; statistics keep updating in the background.
- After "View → Show Status Bar" is turned off, the status bar takes no space.

<a id="source-code-mode-surface"></a>

### 1.8 Source Code Mode surface

Source Code Mode replaces Live Preview and is never shown side by side with it. The text column is centered in the content viewport with a width cap narrower than a normal theme body; line numbers sit to the left of the text column without squeezing the body. On entry the sidebar is temporarily hidden and restored on exit; the scroll position is mapped by logical document position.

> **Stack adaptation (A5):** The Source Code Mode surface is the code-editor mode of gpui-component `Input` (with a tree-sitter grammar for Markdown); see [system architecture · A5](../architecture.md#a5).

<a id="floating-outline"></a>

### 1.9 Floating outline

Besides the sidebar outline there is a floating outline panel: located at the top right of the content viewport, with an "Outline" title and a "Pin to Sidebar" button at the top and the heading list below; once pinned it becomes the sidebar Outline page.

<a id="visual-system-themes-responsive-rules"></a>

## 2. Visual system, themes, and responsive rules

<a id="basic-visual-principles"></a>

### 2.1 Basic visual principles

The interface uses flat backgrounds, thin dividers, and limited shadows. The body is not a floating paper card. Persistent tool buttons have no heavy outlines; they are subdued at rest and fully shown on hover; hover, selected, and focus states MUST be distinguishable.

Body and interface font sizes are independent: the body font size is decided by the theme or "custom font size", while the interface font size is fixed; for overall zoom see [Zoom](#zoom).

<a id="font-roles"></a>

### 2.2 Font roles

| Theme | Body | Headings |
|---|---|---|
| Clean (清简) | Open Sans (bundled), fallbacks Clear Sans, Helvetica Neue, Arial | Same as body, bold |
| Midnight (墨夜) | Helvetica Neue, Helvetica, Arial | Lucida Grande, Corbel preferred |
| Paper (纸页) | PT Serif (bundled), serif | Same as body |
| Folio (书卷) | Vollkorn (bundled), fallbacks Palatino, Times | Same as body |
| Journal (轻刊) | Merriweather (bundled) | Lato (bundled) bold |

- Code uses the monospace font family specified by the theme; CJK characters missing from the primary font are filled in by system fonts.
- The advanced configuration `defaultFontFamily` can change the default fonts for standard/serif/sansSerif/monospace; users can also override fonts in `fonts` of a user theme override file (help document "Custom Fonts").
- Emoji use the operating system's color glyphs; on Windows `monocolorEmoji` switches to monochrome.

> **Stack adaptation (A1):** Font overrides through user.css in the original design are replaced by `fonts` in a user theme override file (`themes/base.user.json` or `themes/<theme-id>.user.json`); see [system architecture · A1](../architecture.md#a1).

<a id="color-roles"></a>

### 2.3 Color roles

No concrete color values are specified, only roles and relative relationships: body background, primary text, secondary text, sidebar background (slightly distinct from the body background), dividers, link color, accent color, current-file row background and marker, hover background, expanded Markdown markup color (subdued), selection background, source block background, error/warning/success colors, and the Focus Mode dimmed color (theme token `focus.blurText`). Light themes use dark text on a light background; the dark theme (Midnight) inverts the light/dark relationship. Interface controls (sidebar, status bar, menus) follow the current theme's colors.

> **Stack adaptation (A1):** The original CSS variable `--blur-text-color` becomes the theme JSON token `focus.blurText`; see [system architecture · A1](../architecture.md#a1).

<a id="five-built-themes"></a>

### 2.4 Five built-in themes

| Theme | Body maximum width (by window width W) | Typographic characteristics |
|---|---|---|
| Clean | 860 by default; 1024 when W≥1400; 1200 when W≥1800 | White background, blue links; bold left-aligned headings with thin dividers under H1/H2; paragraph line height about 1.6 |
| Midnight | 914 by default; 1024 when W≥1400; 1200 when W≥1800 | Dark gray background, light text; mixed heading weights (some levels bold), left-aligned |
| Paper | 40em (about 640) by default; 914 when W≥1400 | Beige paper background, dark serif body; H1 in regular weight with a divider below; blockquotes in italics with a left rule |
| Folio | 960 by default; 1100 when W≥1400 | Near-white background, justified body ([A22](../architecture.md#a22): left-aligned in the editor), larger root font size; H1–H3 centered in regular weight, H3 italic, a short centered rule under H2 |
| Journal | 914 by default; 1100 when W≥1400; 1200 when W≥1700 | White background, purple-toned links; smaller root font size; bold Lato headings left-aligned, heading and body sizes step up at the 768 and 1024 width breakpoints |

- Breakpoints use the window width W, not the remaining body width; the final content box still cannot exceed the available width.
- Block style rules shared by the themes: blockquotes have a left rule, code blocks have a light background and padding, tables have grid lines, horizontal rules are thin lines; concrete values are decided by the theme.
- When the user sets a custom font size, the body scales proportionally from the theme's root font size; interface controls do not grow with it.

> **Stack adaptation (A1):** The five built-in themes are defined as JSON theme files `themes/<theme-id>.json` containing interface color tokens plus body typography/layout tokens (fonts, root font size and root-font-size breakpoints by window width, maximum-width breakpoints by window width, block styles); relative units such as `em` are resolved against the theme's root font size at the current window width. See [system architecture · A1](../architecture.md#a1).

<a id="style-precedence"></a>

### 2.5 Style precedence

Base content styles → window and control styles → current theme → global user theme override `themes/base.user.json` → user theme override for the current theme `themes/<theme-id>.user.json`. User theme overrides can only change presentation; they cannot trigger file operations or hide confirmation dialogs.

Themes can control editor parts through theme tokens: the sidebar width token (`sidebar.width`), the Focus Mode dimmed color (`focus.blurText`), diagram themes and options (`diagram.*`, see [Layout and theme](rendering.md#layout-theme)), and so on.

> **Stack adaptation (A1):** The original `base.user.css`, `<theme name>.user.css`, and CSS variables become JSON user theme override files and theme tokens, with the precedence order unchanged; see [system architecture · A1](../architecture.md#a1).

<a id="overlay-layering"></a>

### 2.6 Overlay layering

From lowest to highest: body and dedicated previews → sidebar → status bar → autocompletion → floating outline → notification banner → File Menu Panel content area / sidebar resize handle / save-failure banner → find bar → File Menu Panel navigation → Preferences panel → Quick Open, editor toolbar → toolbar menus → tooltips. While a modal dialog is open other overlays cannot receive input; a tooltip MUST NOT cover a modal's confirmation button.

<a id="responsive-breakpoints"></a>

### 2.7 Responsive breakpoints

| Scope | Breakpoint | Change |
|---|---|---|
| Main window | W<540 (at launch) | The last sidebar tab is not restored |
| Main window | W≤500 | An open sidebar is hidden; the body's left and right padding narrows |
| Main window | W≤590 | Title area and status bar start at the window's left edge |
| Main window | W≤680 | The find bar spans the whole window width, overlaying the sidebar |
| Main window | W≤1000 | Sidebar defaults to the narrow width; the status bar becomes docked (it floats when there is no sidebar and W≥1000) |
| Main window | W≥1270 | With a sidebar, the status bar floats |
| Theme | W≥1400 / 1700 / 1800 | Body maximum width widens per [Five built-in themes](#five-built-themes) |
| File Menu Panel | ≤660 / ≤586 / ≤530 / ≤400 | Right content area fixed width with navigation taking the remaining width / header title hidden / navigation shrinks to an icon-only bar / long buttons fill the width and the directory column of recent files is hidden |
| File Menu Panel | Window height | The recent files list shows 5, 10, or 13 rows depending on height |
| Preferences | ≤1040 / ≤800 / ≤760 | Labels move above controls / left navigation narrows / left navigation narrows further |
| File list | H≥1000 | Row spacing increases |

After changes to the window, sidebar, find bar, fonts, or theme dimensions, keep the first visible document position and its offset relative to the viewport; do not restore old scroll pixel values that would make the current content jump.

<a id="dark-mode"></a>

### 2.8 Dark mode

The window declares support for both light and dark color schemes. When "Use separate theme in dark mode" is enabled, the user-specified dark theme is used automatically while the system is in dark mode, and the original theme is restored when switching back to light mode.

<a id="menus-popovers-dialogs-notifications"></a>

## 3. Menus, popovers, dialogs, and notifications

<a id="file-menu-panel-unibody-style"></a>

### 3.1 File Menu Panel (Unibody style)

In the Unibody style, clicking the menu button in the title area opens the File Menu Panel covering the whole window (the Classic style uses the menu bar; for the menu tree see [Menu structure (Windows/Linux)](settings.md#menu-structure-windows-linux)).

- Left navigation, top to bottom: New, Open, Save (shows "Saved" when already saved), Save As ┃ Export, Print ┃ Themes, Preferences, About ┃ Close (┃ is a divider). New, Save, Save As, Print, Preferences, and Close are actions; Open, Export, Themes, and About open a right-hand panel.
- Right content area (directly to the right of the navigation):
  - Open: Open and Import buttons; below them a searchable table of recent documents (name, path).
  - Export: main format buttons, "More Formats", image export.
  - Themes: a grid of theme previews, "Open Theme Folder".
  - About: version information, copyright and license information (Apache-2.0), a help link table.
- While open, the sidebar, find bar, and editor toolbar are hidden, and body input is paused but the selection is kept; Escape returns to the body and restores the selection. For responsive behavior see [Responsive breakpoints](#responsive-breakpoints).

<a id="context-menu"></a>

### 3.2 Context menu

- Pops up at the pointer position and moves inward when it would exceed the viewport; submenus open to the right preferably, and to the left when there is not enough room.
- Menu item arrangement: icon/check → text → right-aligned shortcut or submenu arrow; button rows (Cut/Copy/Paste/Delete, format buttons, list buttons) are laid out horizontally in one row.
- A right-click inside the selection keeps the selection; a right-click outside it first moves the insertion point or selects the target block, then builds the menu. Menu item enabled states come from the current command context.
- For menu contents see [Context menus](settings.md#context-menus).

<a id="editor-toolbar"></a>

### 3.3 Editor toolbar

- Off by default (View → Toolbar, or "Appearance → Show Editor Toolbar"). When on, it is a capsule-shaped floating bar horizontally centered in the content viewport and floating at the bottom; when the status bar is docked it sits above the status bar.
- Buttons from left to right: block style, bold, italic, inline code, link, image, quote, list, more. When width is insufficient, list, quote, image, link, code, italic, and bold are moved into "More" in that order until it fits.
- Clicking the toolbar does not clear the body selection. The toolbar is hidden in Source Code Mode, the File Menu Panel, Preferences, modal dialogs, and preview states. "Hide Toolbar" in the "+" menu at the left of a block can turn it off.

<a id="dialogs"></a>

### 3.4 Dialogs

- Dialogs are centered with a backdrop below; overly tall content scrolls internally. The button row is at the bottom, right-aligned.
- Default focus goes to the first editable input or the non-destructive primary button. Escape cancels; Enter submits only in a single-line form or a default-button context.
- After closing, the previous surface, selection, and scroll position are restored. Open/Save/Choose Folder use native system dialogs.
- "General → Reset All Dialog Warnings" restores all confirmation dialogs whose "Don't ask again" was ticked.

<a id="notifications-banners"></a>

### 3.5 Notifications and banners

- A regular notification is a banner at the top of the content viewport: starting from the sidebar's right edge, horizontally centered within the content viewport with a limited maximum width; while shown, the body shifts down ([Content viewport boundary rules](#content-viewport-boundary-rules)). Regular notifications are temporarily hidden while the find bar is open.
- Save-failure banner: persistent above the body, containing the error reason and "Retry / Save As", until success or manual dismissal (dismissing does not clear the unsaved marker).
- Zoom indicator: briefly shows the current ratio when zoom changes.
- The find bar's message row (results after Replace All, etc.) has "Close" and "Undo" buttons.
- Closing a notification only closes the notice and does not cancel background tasks. Content that contains links, buttons, or error details MUST be a notification or popover, and MUST NOT be hidden in an easily dismissed tooltip.

<a id="find-bar"></a>

### 3.6 Find bar

- Overlays the top edge of the content viewport, with its left edge aligned to the content viewport (spanning the whole window when W≤680).
- First row: mode drop-down (Find/Replace) → query input (with three embedded toggles: regex, match case, whole word) → Previous and Next buttons → match count status.
- Second row (replace mode): replacement input → "Replace All", "Replace".
- Third row (when needed): message text → "Close", "Undo".
- Hidden while the File Menu Panel is open.

<a id="quick-open"></a>

### 3.7 Quick Open

- A floating panel horizontally centered in the window, its top attached to the top edge of the content viewport; it does not move when the sidebar is toggled.
- Top to bottom: query input → result list (limited maximum height, scrolls beyond it); results are grouped into three groups: pinned and recent locations, recent files, file search results; each row has the file name above and the relative path below.
- Up/down keys select, Enter opens, Escape or losing focus closes.

<a id="display-modes-zoom-preview"></a>

## 4. Display modes, zoom, and preview

<a id="focus-mode"></a>

### 4.1 Focus Mode

The block that currently has focus keeps its normal color; the rest of the body is dimmed with the theme token `focus.blurText` (light gray when the theme does not define it), and images and SVG become semi-transparent. In code blocks and Source Code Mode only the current line keeps its normal color.

> **Stack adaptation (A1):** The original theme variable `--blur-text-color` becomes the theme JSON token `focus.blurText`; see [system architecture · A1](../architecture.md#a1).
>
> **Stack adaptation (A25):** Source Code Mode shows no Focus Mode dimming; code blocks in Live Preview keep only the current line's color; see [system architecture · A25](../architecture.md#a25).

Focus Mode does not change document content, the number of search results, export styles, or print results.

<a id="typewriter-mode"></a>

### 4.2 Typewriter Mode

The current input line stays at the vertical middle of the content viewport; scrollable padding is added at the top and bottom. The setting "Always keep the insertion point in the middle" is on by default. Preferences provide a "Turn Off Typewriter/Focus Mode" button.

After the user actively scrolls, automatic centering pauses until the next content input; merely moving the mouse does not pull the viewport back.

<a id="zoom"></a>

### 4.3 Zoom

Zoom applies to the entire window interface (including the sidebar and status bar), not only the body. "View → Zoom In / Zoom Out" (Primary+Shift+= / Primary+Shift+−) changes one zoom step at a time (about ×1.2), and "Actual Size" (Primary+Shift+0) restores 100%. Preferences "Appearance → Zoom" offers fixed levels: 57%, 69%, 83%, 100% (default), 120%, 144%, 172%, 207%, 248%, 298%. "Zoom with Ctrl+mouse wheel" is off by default; when on, wheel zoom uses a 500 ms leading-only throttle: within the window only the first action runs, and no trailing action is added. The zoom level is persisted.

> **Stack adaptation (A24):** Zoom scales the window rem size and Sumi's rem-based interface metrics, and the editor body scales its font size, width and padding; hairline borders and scrollbars keep their size; see [system architecture · A24](../architecture.md#a24).

Body font size is independent of zoom: Preferences "Appearance → Font Size" can be Auto (recommended, decided by the theme) or custom 9–24 px.

<a id="read-only-mode"></a>

### 4.4 Read-only mode

"View → Read-Only Mode" is a lock the user applies deliberately and can release at any time. While read-only, navigation, search, selection, copying, and export are allowed; operations that affect file content such as text, checkboxes, tables, and images are not. When file-system permissions are read-only, saving fails and suggests Save As.

<a id="non-markdown-file-preview"></a>

### 4.5 Non-Markdown file preview

Non-Markdown text/code files (such as `.js`, `.json`) open in a read-only code view, with syntax highlighting chosen by extension and line numbers shown. Other types are handed to the system's default application.

This applies to every way of opening a file (File → Open, Open Recent, the file tree and file list, Quick Open, launch arguments and second-instance forwarding). A file counts as text when its extension is not a known binary format (images, audio/video, archives, office documents, fonts, executables), its first 8 KiB contain no NUL byte, and its content is valid UTF-8 (a BOM is dropped). The preview opens in a window of its own and has no document: it cannot be edited or saved, creates no drafts, and its title is the file name; opening the same file again switches to that window. The current document of the window the request came from is left untouched.

> **Stack adaptation (A5):** The read-only code view is a read-only gpui-component `Input` in code-editor mode, with syntax highlighting from the gpui-component highlighter (syntect + two-face grammars); see [system architecture · A5](../architecture.md#a5).

<a id="component-layout-state-contract"></a>

## 5. Component layout and state contract

This chapter describes each component's composition, ordering, alignment, and state changes; it does not specify pixel dimensions, colors, shadows, or corner radii, which are decided by the base styles and the selected theme.

<a id="unified-state-precedence"></a>

### 5.1 Unified state precedence

Control visual states are composed in the order disabled → busy → pressed → keyboard-focus → selected → hover → normal. Disabled does not respond to operations; busy forbids repeated submission. Keyboard-focus cannot be overridden by hover.

Tool buttons in the status bar, the sidebar bottom bar, and similar places are subdued at rest and fully shown on hover; mode buttons that are on are marked with the accent color.

<a id="icons"></a>

### 5.2 Icons

Interface icons come from an icon set distributed with the application; their size follows the text size of the containing control and their color follows the current text color. Controls with icons: the title-area menu button and window buttons, the sidebar bottom bar (outline pin button, view toggle, New File), the status bar (sidebar toggle, More, Source Code/Focus/Typewriter Mode toggles), the find bar (regex/match-case/whole-word toggles, Previous/Next), the file tree (folder disclosure arrows, file icons by file type), toolbar buttons, and the table toolbar. Actions without a suitable icon use text labels.

> **Stack adaptation ([A20](../architecture.md#a20)):** The icon font of the original design is replaced by an SVG icon set distributed with the application (gpui-component `Icon` with GPUI Kit assets, plus Sumi's own icons); the rules that size follows the text size and color follows the current text color are unchanged.

<a id="overlay-layering-form"></a>

### 5.3 Overlay layering and form

- Flat regions (body, sidebar, status bar) have no shadow.
- Menus, popovers, and autocompletion are bordered overlays with a light shadow, appearing near their trigger and moving inward when they would exceed the viewport.
- Quick Open is a floating panel centered at the top of the window, with a noticeably stronger shadow than regular menus.
- The editor toolbar is a capsule-shaped floating bar centered at the bottom of the content viewport.
- Modal dialogs are centered with a semi-transparent backdrop below.
- Tooltips are small text bubbles that wrap long text and never truncate the action name.

For layering from lowest to highest see [Overlay layering](#overlay-layering).

<a id="component-composition-states"></a>

### 5.4 Component composition and states

| Component | Composition and arrangement | State changes |
|---|---|---|
| File tree row | Indentation (by level) → disclosure arrow (directories) → icon → name | Hover background; current file distinguished by background + left marker line; separate keyboard focus ring |
| File list row | Top: file name (bold); middle: content excerpt (at most two lines); bottom: modified time | Current item background; larger row spacing in tall windows |
| Outline item | Indented step by step by heading level; a disclosure arrow in front in collapsible mode | Current heading highlighted; with no headings, shows "Outline is empty" |
| Code block | Code area; when focused a language input appears at the bottom right; line numbers (optional) on the left | With an unknown language, editable as plain text |
| Math/diagram | When focused, source input above and preview below; numbering tag input at the top right of a math block | On error, the error message is shown inside the block |
| Table | When focused, a toolbar above (size, alignment, delete, more); drag handles appear at row and column edges | Text selection within cells is distinct from whole row/column selection |
| Image | Shown at its intrinsic aspect ratio, scaled down to the body width when too wide | When focused, expands to show the Markdown source; on load failure shows alt and path |
| Menu item | Icon/check → text → right-aligned shortcut or submenu arrow | Hover background highlight; checked items show a check |
| Setting item | Label → control → description text (secondary color, below the control) | Disabled rather than removed when dependencies are unmet |
| Search hit | Text highlight | The current hit is more prominent |
| Status bar | See [Status bar](#status-bar) | Mode buttons expand on hover; a save error shows a text entry |

<a id="field-order-each-preferences-group"></a>

### 5.5 Field order of each Preferences group

See the table in [Settings in each group (in interface order)](settings.md#settings-each-group-interface-order); that table defines the order. Conditional rules: when diagrams are off, their related options are kept; when a dependency is unmet (for example "Add ./ to relative paths" depends on "Prefer relative paths", and "Save when switching files in the sidebar" when auto save is on), the control is disabled rather than removed from the form; items that need a restart, such as window style, are annotated.

> **Stack adaptation (A15):** The Preferences window is built with gpui-component setting, form, and similar components; field order and conditional rules are unchanged; see [system architecture · A15](../architecture.md#a15).

<a id="dialogs-empty-states"></a>

### 5.6 Dialogs and empty states

- Save failure: a banner above the body containing the error reason plus "Retry" and "Save As"; dismissing the banner does not clear the unsaved marker.
- External modification (with unsaved content): a confirmation dialog "The file has been modified by another program. Reload it from disk?", with buttons "Reload" and "Cancel".
- Closing an unsaved document: dialog buttons "Save", "Don't Save", "Cancel".
- No search results: show a no-results notice, without error red.
- File too large: the body area shows a notice page suggesting opening it in Source Code Mode.
- Sidebar with no open folder: the Files page shows an "Open Folder" entry.
- Pandoc not installed: when exporting/importing the corresponding formats, show a notice with a download link.
- Handing images to an upload tool for the first time: a confirmation dialog explains that local image paths will be provided to a third-party program.

The meaning conveyed by the wording, the order of operations, and the default action MUST be consistent; localization may adjust phrasing but MUST NOT change the risk of an action.

<a id="typesetting-constraints"></a>

### 5.7 Typesetting constraints

Vertical spacing of headings, paragraphs, lists, code, tables, math, and HTML within one theme is handled uniformly by the theme's rules.

Paragraphs have no first-line indent by default; after "Indent first line of paragraphs" is enabled, lists/headings/tables are not indented. Nested lists/blockquotes indent further from the start of the parent text. An image alone in a paragraph is aligned per the theme; images mixed into text align on the baseline.

A custom font size scales the body proportionally from the theme's root font size; interface control sizes do not change. The dedicated font size of image export only applies to exported content.
