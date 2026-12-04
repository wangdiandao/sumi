# Product scope, startup, and release criteria

English | [中文](product.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [system architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="specification-authority-product-scope"></a>

## 1. Specification authority and product scope

<a id="authority-this-specification"></a>

### 1.1 Authority of this specification

This specification is the single design specification of the Sumi (墨) Markdown editor, distributed by chapter across the documents in `docs/design/`. Features, interactions, timing, layout, data formats, and error behavior are defined jointly by the rules and examples in this specification, without relying on external design attachments. The input/output vectors in [Deterministic input, operation and result vectors](acceptance.md#deterministic-input-operation-result-vectors) are normative requirements, not reports of executed tests.

The interpretation order for any given behavior is: rules and vectors explicitly scoped to the scenario → general behavior rules → default settings. Vectors cannot implicitly override safety and data-protection conditions. A conflict between rules is a specification defect; an implementer MUST NOT freely pick one and then claim conformance.

"MUST" (必须) denotes product behavior that cannot be omitted; "MUST NOT" (禁止) denotes behavior an implementation must never exhibit; "MAY" (允许) only denotes user operations or configuration ranges explicitly listed, and does not mean developers may change defaults on their own. Default values in tables are the effective values on first launch with no user configuration. Options not enabled by the current feature MUST keep their configuration but have no effect.

The product behavior specification itself is technology-neutral: features, interactions, and acceptance are not conditioned on programming language, UI framework, runtime container, text-editing component, parsing library, math typesetting component, diagram component, storage engine, or export converter. Sumi's implementation stack (Rust, GPUI, GPUI Kit, and gpui-component) is locked by the [system architecture](../architecture.md); however its internal components are combined, it MUST produce the logical documents, user interactions, persisted results, and acceptable interface presentation defined here. Data structures in this specification are logical contracts and do not require identical memory layouts.

> **Stack adaptation:** Mechanisms in the original design that depend on a browser or Electron have been replaced with GPUI-native solutions per [system architecture · design adaptations](../architecture.md#design-adaptations), and are marked as "Stack adaptation (A#)" at the affected items; unmarked behavior, defaults, timing, layout, and precedence are unchanged.

This specification defines the behavior the product must reach; it is not a test claim about finished software. A release MUST pass the quality and acceptance sections ([Accessibility, internationalization, and quality targets](quality.md#accessibility-internationalization-quality-targets), [Complete acceptance matrix](acceptance.md#complete-acceptance-matrix), [Design closure and release decision](#design-closure-release-decision), [Deterministic input, operation and result vectors](acceptance.md#deterministic-input-operation-result-vectors)) and the layout, format, and deployment contracts ([Component layout and state contract](interface.md#component-layout-state-contract), [File format, language capability, and serialization contracts](document.md#file-format-language-capability-serialization-contracts), [Deployment, startup, and verification boundaries](#deployment-startup-verification-boundaries)); "the documentation is complete" cannot substitute for software quality verification.

<a id="product-positioning"></a>

### 1.2 Product positioning

Sumi is a cross-platform, high-performance, lightweight live-preview Markdown editor. The main editing area holds a single body of text: users edit the typeset content directly; when the insertion point enters a piece of syntax its markup is shown, and when it leaves the markup collapses. The full-text markup mode (Source Code Mode) is a complete editing entry point and shares the same document with Live Preview.

Target platforms are Windows, macOS, and Linux. Native file dialogs, system window decorations, and system IME candidate windows MAY follow the host operating system; body editing, document format, themes, menu semantics, timing policy, and save rules MUST be identical.

The product MUST support:

- Creating, opening, editing, saving, saving as, moving, reopening with an encoding, reloading from disk, printing, and multi-format export of local documents.
- Markdown block and inline syntax, local markup expansion, complete undo/redo, and input methods.
- Tables, code blocks, math, diagrams, raw HTML content (including audio/video and iframe embeds), images, and attachments.
- Sidebar file tree, file list (article list), outline, in-document find and replace, Quick Open, and workspace full-text search.
- Source Code Mode (full-text markup mode), Focus Mode, Typewriter Mode, read-only mode, and preview of non-Markdown text files.
- Global Preferences, file-level settings (YAML front matter and the File Settings window), an advanced configuration file, five built-in themes, and user themes.
- Auto save (off by default), unsaved draft backup and recovery, reload on external modification, and same-document synchronization across windows.
- Copying/moving/uploading images (via third-party upload tools or custom commands), and import/export through external converters.
- Update checks, a welcome page, and help documentation.
- Keyboard operation, assistive-technology semantics, and interface zoom.

> **Stack adaptation (A6):** Audio/video and iframe embeds are rendered as placeholder cards (showing the source URL with an "open externally" action) instead of playing media or loading web pages inside the body; see [system architecture · A6](../architecture.md#a6).

> **Stack adaptation (A7):** Printing and PDF export use Sumi's own paged layout written to PDF by `krilla`; printing submits the same paged result; see [system architecture · A7](../architecture.md#a7).

<a id="capabilities-explicitly-out-scope-this-version"></a>

### 1.3 Capabilities explicitly out of scope for this version

This version does not include real-time multi-user collaboration, cloud document storage within a user-account system, a plugin marketplace, PDF editing, scanned-document recognition, arbitrary web browsing, or document tabs (Windows/Linux).

A workspace is one local directory chosen by the user; a window has only one active document at a time. Multiple windows are allowed; recent files, Quick Open, the sidebar file list, and "Switch Between Open Documents" (Primary+Tab) serve as document-switching entry points.

<a id="measurement-conventions"></a>

### 1.4 Measurement conventions

- Interface dimensions use logical pixels; all coordinates are relative to the window client area and exclude native OS window borders.
- Time is in milliseconds; capacity uses binary units: KiB, MiB.
- Line breaks inside the document are normalized to LF; the original on-disk line endings are kept as a file attribute.
- Logical text positions are expressed as Unicode scalar value offsets; caret movement and deletion operate on extended grapheme cluster boundaries. A runtime that uses other index units MUST convert.
- User-visible ordering does not depend on the iteration order of underlying collections.
- Deadlines in this specification apply while the application is in the foreground and its event loop can run. Thread blocking, system sleep, and OS scheduling MUST NOT be misreported as changes of timer parameters; after resuming, the owning document and version of a task MUST be re-validated.

<a id="conformance-boundaries"></a>

### 1.5 Conformance boundaries

This specification distinguishes four dimensions: document format and interpretation of existing files, keyboard/mouse behavior and history boundaries, interface layout, and save and task safety. The first two MUST be verified with exact inputs and outputs; the interface is verified by region composition, ordering, alignment, visibility conditions, breakpoints, and layering, not pixel-by-pixel comparison, with colors, font sizes, shadows, corner radii, and similar details governed by the selected theme and base styles; safety policies MUST NOT be degraded to reproduce incidental defects.

During implementation it is forbidden to add, without a version change, "optimizations" such as more uniform undo, a moving narrow-screen sidebar, changed default export sizes, or replacing a theme's primary font. These all change user-observable behavior. Fixing stale-task overwrites, file loss, and unsafe execution are not defects to be preserved; the safety contracts explicitly stated in this specification MUST be used.

Internal component composition and algorithms may be chosen freely within the stack locked by the [system architecture](../architecture.md), but language dialects, output formats, and capability versions MUST satisfy [File format, language capability, and serialization contracts](document.md#file-format-language-capability-serialization-contracts). Actual on-screen latency, font rasterization, and native platform dialogs still require release acceptance; this specification does not claim that all runtime conditions have been measured or verified.

<a id="first-launch-default-settings"></a>

## 2. First launch and default settings

<a id="default-state"></a>

### 2.1 Default state

| Item | Default |
|---|---|
| Window | Opens centered in the screen work area the first time; later restores the last window position and size |
| Window style | Windows/Linux: Classic (native system title bar + menu bar); can be changed to Unibody (custom-drawn title area), takes effect after restart |
| Document | One blank untitled document with the insertion point at the start of the first paragraph |
| Editing mode | Live Preview |
| Sidebar | Hidden on first launch; later restores the user's choice |
| File view | File tree (a file list / article view is also available) |
| Status bar | Shown |
| Editor toolbar | Off |
| Theme | Clean (清简); "Use separate theme in dark mode" off |
| Body font size | Auto (decided by the theme, normally 16 px); customizable 9–24 px |
| Interface zoom | 100% |
| Focus / Typewriter Mode | Off / Off; when Typewriter Mode is on, "Always keep the insertion point in the middle" is on |
| Inline math | Off (must be enabled in Preferences); block math `$$` is always available |
| `\(...\)` / `\[...\]` math delimiters | On |
| Physics package, automatic equation numbering | Off / No numbering |
| Code block math (` ```math `) | Off; can be enabled in settings |
| Diagrams (sequence, flowchart, Mermaid) | Off; can be enabled in settings |
| Strikethrough, task lists, tables, footnotes, table of contents, YAML front matter, autolinks | On |
| GitHub-style callouts | Off; can be enabled in settings |
| Highlight, subscript, superscript | Off; each can be enabled separately |
| Emoji and its autocompletion | On |
| Strict mode | On |
| Code line numbers / soft wrap / code indentation | Off / On / 4 |
| Default code language | None |
| Auto-pair brackets and quotes / auto-pair Markdown markup | On / Off |
| Smart quotes / smart dashes | Off / Off |
| Spell check | Auto-detect language; apart from the built-in English dictionary, other dictionaries are downloaded on demand |
| Auto save | Off |
| Unsaved draft backup | Always on (no switch); the draft folder can be opened from Preferences |
| When inserting images | No special action (keep the original path) |
| Image upload service | None |
| Allow automatic image upload from YAML | Off |
| New file encoding / line endings | UTF-8 without BOM / CRLF on Windows, LF on other platforms |
| New file extension | `.md` |
| `.textbundle` / `.textpack` support | On (no UI switch) |
| List indentation (on save) | Auto (usually 2) |
| Default copy | Rich text + Markdown source as plain text ("Copy Markdown source as plain text" on) |
| Copy/cut the whole line without a selection | Off |
| Single line breaks | Consecutive whitespace and single line breaks are preserved while editing; preserved on export/print |
| Record recent files and folders | On |
| On launch | Open a new file |
| Automatically check for updates | On |
| Custom styles | Not set |

> **Stack adaptation (A9):** The Classic style keeps the native system title bar and draws the menu bar below it with gpui-component `AppMenuBar` (macOS uses a native app menu built from the same command table); the Unibody custom title area uses gpui-component `TitleBar`; see [system architecture · A9](../architecture.md#a9).

> **Stack adaptation (A8):** Spell check uses `spellbook` (pure Rust, Hunspell-compatible), with the en_US and en_GB dictionaries bundled and other `.aff`/`.dic` dictionaries downloaded on demand; see [system architecture · A8](../architecture.md#a8).

> **Stack adaptation (A1):** "Custom styles" refers to the user theme override files `themes/base.user.json` and `themes/<theme-id>.user.json` (replacing user.css); see [system architecture · A1](../architecture.md#a1).

<a id="startup-restoration"></a>

### 2.2 Startup restoration

Startup behavior is decided by the Preferences option "On launch", one of four: open a new file; restore the last closed folder; restore the last closed files and folder; open a specified folder. Theme, zoom, sidebar state, and window position are always restored. When unsaved drafts exist, files on disk are not automatically overwritten; the user can open the draft folder via "Recover Unsaved Drafts" (see [Draft backup scheduling](workspace.md#draft-backup-scheduling)).

After first installation a welcome page is shown: choose the interface language (see [Welcome, updates, and help](#welcome-updates-help)).

When launch arguments specify files or folders, they are opened first. The application is single-instance: a second launch forwards its arguments to the running instance. When a file does not exist, an open failure is shown and no file of the same name is created automatically; only an explicit "New File" or "Save" can create one.

> **Stack adaptation (A12):** Single instance and argument forwarding are implemented with a single-instance lock plus a local socket (`interprocess`); see [system architecture · A12](../architecture.md#a12).

By default, opening the same path switches to the window that already has the file open. When the user executes "Open in New Window", the same document MAY appear in multiple windows, following the synchronization rules of [Multiple windows and synchronization](workspace.md#multiple-windows-synchronization).

<a id="setting-precedence"></a>

### 2.3 Setting precedence

Setting precedence is fixed as: product defaults → global Preferences (including the advanced configuration file) → settings of the current file (YAML front matter fields and fields written by the File Settings window) → temporary state of the current session (such as read-only mode or Focus Mode). There is no workspace-level settings layer. Only fields listed in [Settings, theme management, and spell checking](settings.md#settings-theme-management-spell-checking) can enter the file layer. Unknown fields are kept as document content and are not executed as application commands.

<a id="design-closure-release-decision"></a>

## 3. Design closure and release decision

<a id="frozen-decision-list"></a>

### 3.1 Frozen decision list

| Design domain | Locked content |
|---|---|
| Product form | Desktop, local-first, single-document windows, multi-window synchronization, update checks |
| Document language | Base dialect, extensions, precedence, interactive conversions, preservation of unknown syntax |
| Data consistency | Authoritative text, derived nodes, revision/epoch, transactions, selection mapping |
| Core editing | Enter/Backspace/Tab/IME, markup expansion, caret, undo grouping |
| Rendering | Initial/partial updates, dedicated surfaces, task identity, caching, cancellation |
| Advanced content | Tables, math, diagrams, HTML, images, table of contents, footnotes, and statistics |
| Interface | Region composition, ordering, breakpoints, themes, layering, menus, and dialogs |
| Timing | Input, search, rendering, save, and cancellation policies |
| Local files | Filtering, scanning, watching, file operations, external modification |
| Persistence | Save flow, auto save, draft backup and recovery |
| Multi-window | Focused window emits increments, full-text sync compensates |
| Export | Built-in formats, Pandoc formats, custom commands, export profile fields |
| Settings | Preference groups, defaults, file-level settings, advanced configuration |
| Security | Documents are never executed; external commands only come from user configuration |
| Quality | Platforms, fonts, performance, accessibility, full acceptance, and blocking conditions |

How things are technically implemented is not an open product-behavior question: the stack is locked by the [system architecture](../architecture.md), and implementers may freely choose component composition and internal algorithms within it, but MUST NOT change the inputs, outputs, states, defaults, layout, or user-visible behavior frozen in this table.

<a id="implementation-consistency"></a>

### 3.2 Implementation consistency

Each feature has exactly one business-rule entry point; the interface, shortcuts, file events, and automatic tasks call that entry point. All configuration is normalized into an effective settings object when read; all tasks carry an identity and cancellation; all content writes go through a transaction or persistence contract.

Product delivery MUST include a runnable installer, built-in offline rendering resources (math, diagrams, code highlighting), a built-in English spelling dictionary, and complete error messages. External converters such as Pandoc are not bundled; installation is suggested on demand.

<a id="release-gates"></a>

### 3.3 Release gates

1. The [Complete acceptance matrix](acceptance.md#complete-acceptance-matrix) and the exact vectors of [Deterministic input, operation and result vectors](acceptance.md#deterministic-input-operation-result-vectors) pass within their applicable scope on the target platforms; "not applicable" is limited to native system differences and MUST state the corresponding alternative path. The layout, format, and deployment contracts ([Component layout and state contract](interface.md#component-layout-state-contract), [File format, language capability, and serialization contracts](document.md#file-format-language-capability-serialization-contracts), [Deployment, startup, and verification boundaries](#deployment-startup-verification-boundaries)) are met as well.
2. No known data loss, permission overreach, false save success, or asynchronous cross-document contamination issues.
3. The performance gates of [Accessibility, internationalization, and quality targets](quality.md#accessibility-internationalization-quality-targets) pass, and layout is reproducible.
4. Every declared import/export format is verified with real samples (Pandoc formats are verified in an environment with Pandoc installed).
5. Auto save, draft backup, external modification, and multi-window synchronization have undergone fault-injection testing.
6. Items that have not passed MUST NOT be shown as complete; when the specification truly needs to change, raise the design version and update features, settings, timing, and acceptance together; implicitly changing behavior only in the implementation is forbidden.

<a id="definition-done"></a>

### 3.4 Definition of done

Done means users can open, edit, render, manage, recover, and export Markdown documents as defined in this specification, and obtain deterministic results in normal, abnormal, cancelled, racing, and permission-restricted scenarios. Visual consistency, interaction consistency, and data safety MUST all be satisfied; completing only one of them is not enough.

<a id="deployment-startup-verification-boundaries"></a>

## 4. Deployment, startup, and verification boundaries

<a id="installation-directories"></a>

### 4.1 Installation and directories

Windows uses a standard installer/uninstaller (the installation directory contains the uninstaller), which can associate Markdown files during installation; uninstalling does not delete user documents. The `resources` directory under the installation directory is replaced or deleted on update/uninstall; user files MUST NOT be placed in it.

The user data directory (`%APPDATA%\<app name>` on Windows) contains: Preferences, `conf/conf.user.json`, `themes/` (user themes and user theme override files), drafts and backups, the pasted-image cache, the spelling user dictionary, downloaded dictionaries, upload tools, and recent records (`recent.json`).

> **Stack adaptation (A1):** User styles in `themes/` are JSON theme override files (`base.user.json`, `<theme-id>.user.json`) replacing user.css; see [system architecture · A1](../architecture.md#a1).

The release package contains body editing, the five built-in themes and their fonts, offline code highlighting/math/diagram capabilities, the English spelling dictionary, and help documentation. Pandoc is not bundled.

<a id="launch-arguments-file-associations"></a>

### 4.2 Launch arguments and file associations

The command line accepts zero or more file or folder paths; on Windows, after the installation directory is added to PATH, invoke `<executable> file.md`; on macOS use `open -a <app name> file.md`; on Linux invoke the executable directly. The application is single-instance; a second launch forwards its arguments to the running instance. The Windows taskbar jump list "New" opens a new window with an internal argument.

> **Stack adaptation (A2):** The original mechanism of appending Chromium launch arguments through the advanced configuration `flags` (with production builds rejecting debug-port arguments) does not apply to GPUI; Sumi does not provide this configuration item; see [system architecture · A2](../architecture.md#a2).

> **Stack adaptation (A12):** Arguments of a second launch are forwarded to the running instance through a local socket (`interprocess`); see [system architecture · A12](../architecture.md#a12).

No user-level switches such as `--readonly` or `--safe-mode` are provided; read-only mode is toggled from the View menu.

<a id="specification-contracts-are-separate-from-measured"></a>

### 4.3 Specification contracts are separate from measured results

This specification locks the rules to implement and the expected outputs. Performance thresholds, static delays, and exact vectors do not imply that they have already been executed and passed on any application. The implementation team MUST record, for each acceptance item, the platform, version, client area, document, operation sequence, and result.

Implementation style, language, framework, and component names are not acceptance content; inputs and outputs, error boundaries, history semantics, interface layout, and data safety are.

<a id="boundaries-that-still-need-runtime-verification"></a>

### 4.4 Boundaries that still need runtime verification

Actual on-screen latency, OS IME composition events, print-driver results, font anti-aliasing, automatic layout of complex diagrams, and cross-platform native controls must be measured before consistency can be claimed.

<a id="closure-check-this-version"></a>

### 4.5 Closure check for this version

- Features, defaults, visible states, and editing and mode history boundaries are specified by the product, interface, document, editing, rendering, workspace, export, settings, and quality specifications.
- File-level metadata, containers, language capabilities, and import/export dialects are completed by [File format, language capability, and serialization contracts](document.md#file-format-language-capability-serialization-contracts).
- Component composition, state combinations, and settings order are fixed by [Settings, theme management, and spell checking](settings.md#settings-theme-management-spell-checking) and [Component layout and state contract](interface.md#component-layout-state-contract).
- Character-exact text, caret, Undo, resource paths, equation numbering, timing, and layout vectors are provided by [Deterministic input, operation and result vectors](acceptance.md#deterministic-input-operation-result-vectors).
- The welcome page, updates, and help are specified by [Welcome, updates, and help](#welcome-updates-help).

<a id="welcome-updates-help"></a>

## 5. Welcome, updates, and help

<a id="welcome-page"></a>

### 5.1 Welcome page

The first launch shows a welcome page: choose the interface language. "Help → Welcome…" opens it again.

> **Stack adaptation (A15):** The welcome page is a GPUI window or panel built from gpui-component (setting, form, dialog, and similar) components; see [system architecture · A15](../architecture.md#a15).

<a id="updates"></a>

### 5.2 Updates

- Update checks query the project's GitHub Releases. "Help → Check for Updates…" and "General → Check for Updates" check manually; "Automatically check for updates" is on by default.
- When a new version is found an update window appears: it shows the release notes and offers "Download", "Skip This Version", and "Remind Me Later". On Windows the installer is downloaded, its SHA-256 is verified, it is installed silently, and the application restarts.
- "Include pre-releases" (off by default) makes update checks also consider pre-release versions.

> **Stack adaptation (A13):** Updates are performed by Sumi's own updater: download the installer from GitHub Releases, verify SHA-256, and on Windows install silently with NSIS then restart; see [system architecture · A13](../architecture.md#a13).

<a id="help-about"></a>

### 5.3 Help and About

The Help menu opens the bundled Markdown help documents (Quick Start, Markdown Reference, Install and Use Pandoc, Custom Themes, Using Images, Data Recovery and Version Control, Acknowledgements, Change Log, License Agreement (the Apache-2.0 `LICENSE`), and so on) inside the application; "Official Website", "Feedback", and "More Themes" open the project repository, the issue tracker, and the themes page in the browser. "About" shows the version number plus copyright and license information (Apache-2.0); in the Unibody window style the About panel also contains the help link table.
