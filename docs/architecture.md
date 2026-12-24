# System architecture

English | [中文](architecture.zh.md)

Sumi (墨) is a high-performance, modern, and elegant cross-platform Live Preview Markdown editor built with **Rust** and **GPUI (via GPUI Kit: `gpui-base` + `gpui-component`)**, targeting Windows, macOS, and Linux. Product behavior is defined by the [product specification](index.md#product-spec); this document locks the implementation stack and describes module boundaries, core subsystems, the adaptations for places where the specification conflicts with the stack, and the key decision record.

The behavior, defaults, timing, layout, and data contracts in the product specification are technology-neutral; this document only decides "how to implement" and MUST NOT use implementation convenience to change observable behavior defined by the specification. Deviations from the specification are allowed only in the [design adaptations](#design-adaptations) table and are marked `Stack adaptation (A#)` in the corresponding specification sections.

<a id="core-architectural-principles"></a>

## 1. Core architectural principles

1. **Single authoritative text**: the authoritative state of each document is its newline-normalized Markdown text buffer and revision number; the block tree, inline markup, visual results, outline, word count, and search hits are derived structures bound to a revision ([Authoritative state](design/document.md#authoritative-state)). A view is never the only persisted source.
2. **Single business entry point**: each feature has exactly one business-rule entry point, called by the UI, shortcuts, file events, and automatic tasks alike; every content write goes through a transaction ([Transaction contract](design/document.md#transaction-contract)) or a persistence contract, and every configuration is normalized into an effective settings object when read ([Implementation consistency](design/product.md#implementation-consistency)).
3. **Headless backend**: the document model, parsing and serialization, editing-command semantics, derived rendering, workspace, persistence, settings, themes, export, spelling, and online services all live in crates that do not depend on GPUI, so the [acceptance matrix and deterministic vectors](design/acceptance.md) can be verified entirely with headless tests.
4. **Tasks carry identity and are cancellable**: every asynchronous task carries `documentId`, `epoch`, node revision, theme revision, and a cancellation token, re-validates its identity on completion, and is marked stale with its resources released on mismatch ([Committing asynchronous results](design/rendering.md#committing-asynchronous-results), [Asynchronous tasks, caching, and rendering barriers](design/rendering.md#asynchronous-tasks-caching-rendering-barriers)).
5. **GPUI-native rendering**: body text, dedicated editing surfaces, math, diagrams, and the HTML safe subset are all drawn by GPUI; no WebView is used for editing or regular preview. UI controls reuse `gpui-component` throughout, avoiding two implementations of themes, zoom, selection, and input methods.
6. **One-way compile-time dependencies**: the Cargo workspace enforces a one-way DAG; only `sumi-editor` and `sumi-app` may depend on the GPUI stack.
7. **Data safety first**: saving, autosave, draft backup, external modifications, and multi-window sync follow the safety contracts in the specification; speed is never bought with false success, truncation, or silent substitution ([Release gates](design/product.md#release-gates)).
8. **Document content is data**: documents, images, diagrams, HTML, and imported files cannot grant permissions, launch programs, or change configuration; external commands come only from explicit user configuration in Preferences ([Permission boundaries](design/quality.md#permission-boundaries)).

<a id="tech-stack"></a>

## 2. Technology stack lock

This section is the project's technology stack lock list. Adding, replacing, or upgrading a core dependency in the tables below (especially the GPUI Kit version line) requires changing this document first and justifying it in the PR. Versions in the tables are the locked baseline; exact patch versions are governed by `Cargo.lock`.

### 2.1 Language, toolchain, and UI framework

| Area | Locked choice | Baseline version | Constraints |
| --- | --- | --- | --- |
| Language and toolchain | Rust (edition 2024), locked by `rust-toolchain.toml` | `1.100.0`, with `clippy` and `rustfmt` | All crates inherit `[workspace.package]` and `[workspace.lints]` |
| UI framework | GPUI (Zed's GPU-accelerated UI framework, `gpui-pre` snapshot) | `gpui-pre =0.3.15` (pinned by GPUI Kit) | Brought in only through `gpui-kit`; declaring `gpui-pre` / `gpui-component` / `gpui-base` versions separately in the workspace is forbidden, to avoid GPUI snapshot mismatches |
| Application framework | GPUI Kit: the single `gpui-kit` dependency, re-exporting GPUI, `gpui-base`, `gpui-component`, and assets | `gpui-kit =0.12.0`, with the default `gpui-pre` backend | The `gpui-fast` backend is not enabled; upgrading the version line requires full verification of the editor, input methods, and UI tests |
| UI controls | `gpui-component`: title bar, menu bar/context menus, sidebar, tree, list/virtual list, dialogs, notifications, popovers, tooltips, settings pages, forms, inputs/code editor, tabs, status bar, resizable panels, scrollbars, and more | Follows `gpui-kit` | All application controls use `gpui-component` first; where custom drawing is truly needed, build on `gpui-base` behavior and accessibility and reuse the same theme tokens |
| Interaction foundations | `gpui-base`: focus, keyboard navigation, text-input host and IME, selection, motion, AccessKit accessibility | Follows `gpui-kit` | The Live Preview editing surface is built on `gpui-base`'s text host and IME facilities |
| UI tests | `#[gpui_kit::test]` and `gpui_kit::test` (drive real components in headless windows) | Follows `gpui-kit` (`test-support` feature) | See [Development guide · Testing conventions](development.md#testing-conventions) |

Explicitly not adopted: `gpui-shell` (JavaScript extension runtime; a plugin marketplace is out of scope for this version, [Capabilities explicitly out of scope for this version](design/product.md#capabilities-explicitly-out-scope-this-version)), `gpui-webview` (see [A6](#a6)), the `gpui-fast` backend, and Electron / Tauri / any browser runtime.

### 2.2 Domain dependencies

| Capability | Locked choice | Baseline version | Purpose |
| --- | --- | --- | --- |
| Text buffer | `ropey` | `=2.0.0-beta.1` (same as `gpui-component`) | Authoritative text rope, Unicode scalar offsets |
| Graphemes and words | `unicode-segmentation` | `1.13` | Extended grapheme cluster boundaries, whole-word checks |
| Normalization | `unicode-normalization` | `0.1` | NFC normalization for heading anchor slugs (reason: the standard library has no Unicode normalization) |
| Emoji shortcodes | `emojis` | `0.9` | Static `:shortcode:` to emoji mapping (reason: avoids maintaining our own Unicode emoji shortcode table) |
| Markdown parsing | `pulldown-cmark` (offset iterator) | `0.13` | CommonMark 0.31.2 / GFM tokens and source ranges; Sumi implements dialect extensions, incremental reparsing, and node identity on top |
| Encodings | `encoding_rs` + `chardetng` | `0.8` / `1.0` | BOM/UTF-8 detection, about 20 legacy code pages, confidence-based detection |
| Regular expressions | `fancy-regex` | `0.21` | One regex contract for document find/replace and workspace search (lookaround, named groups) |
| Workspace search | `ignore` + `grep-searcher` + `grep-matcher` | `0.4` / `0.1` / `0.1` | In-process traversal and line-oriented search, with the matcher wrapping `fancy-regex` |
| File watching and trash | `notify` / `trash` | `9` / `5` | External-modification detection, file-tree refresh, deleting to the trash |
| Containers | `zip` | `9` | `.textpack` extraction and write-back |
| Math typesetting | RaTeX (`ratex-parser`, `ratex-layout`, `ratex-svg`, and others) | `0.1.16` | KaTeX-compatible layout, SVG output; the numbering/reference/macro layer is implemented by Sumi |
| Diagrams | `merman` | `0.11` | Mermaid 11.x parsing, deterministic layout, and SVG; `flow` / `sequence` are native Sumi ports |
| Code highlighting | `syntect` + `two-face` (the same grammar set as the `gpui-component` highlighter) | Follows `gpui-component` | About 110 highlighting modes; tree-sitter grammars for Markdown Source Code Mode |
| Code indentation | `tree-sitter` + grammar crates (bash, c, cpp, css, go, html, java, javascript, json, python, rust, typescript) | `0.26` | Language-aware "auto indent" of code blocks in `sumi-render`, without GPUI (reason: indentation needs a syntax tree and syntect only yields tokens; the same tree-sitter line as `gpui-component`) ([A5](#a5)) |
| HTML | `html5ever` | `0.40` | Parsing the raw-HTML safe subset, converting pasted HTML to Markdown |
| Export layout | `parley` + `fontique` | `0.14` | Headless text layout and font fallback for export and printing |
| PDF | `krilla` + `krilla-svg` | `0.8` | Searchable text, heading bookmarks, metadata, embedded SVG math and diagrams |
| Raster | `resvg` / `tiny-skia` / `image` | `0.47` / `0.12` / `0.25` | Image export, SVG rasterization, image decoding and size probing (reason for `0.47`: it is the `resvg` / `usvg` line `krilla-svg 0.8` is built on, so one parsed SVG tree feeds both the PDF and the raster output) |
| Glyph outlines | `skrifa` | `0.49` | Glyph outlines of the fonts `parley` chose when rasterizing the export layout, and variable-font axis values for the PDF (reason: same `read-fonts` line as `fontique 0.14`; `tiny-skia` has no text rendering) |
| Spell checking | `spellbook` + `whatlang` | `0.4` / `0.18` | Hunspell-compatible dictionaries, on-demand dictionary downloads, automatic language detection |
| Clipboard | GPUI clipboard + `arboard` | `3.7` | Plain text/images through GPUI; the HTML rich-text flavor through `arboard` |
| Single instance | `interprocess` | `2.4` | Forwarding launch arguments over a local socket / named pipe |
| Settings | `serde` + `serde_json` + `jsonc-parser` | `1` / `1` / `0.34` | `conf.user.json` (comments allowed) and Preferences storage |
| Networking | `ureq` (rustls) | `3.5` | Checking GitHub Releases for updates, downloading installers, downloading spelling dictionaries and upload tools; loading remote images in documents in the editor (`sumi-editor`, [Network and privacy](design/quality.md#network-privacy)) |
| MathML | `pulldown-latex` | `0.8` | TeX → MathML conversion for "Copy as MathML" ([A17](#a17)) |
| macOS platform bridge | `objc2` / `objc2-foundation` | `0.6` / `0.3` | macOS capabilities GPUI does not provide, such as system file versions (NSFileVersion) ([A18](#a18)) |
| Hashing and atomic writes | `sha2` / `tempfile` / `directories` | `0.11` / `3` / `6` | Disk-baseline hashes, installer verification, same-directory temporary file + atomic replace, user data directory |
| Local time | `chrono` (already a GPUI dependency) | `0.4` | Local calendar date and time-zone offset for draft file names (`date-filename.md`) |
| Internationalization | `rust-i18n`, `sys-locale` | `4.2`, `0.3` | Localized resources for UI strings; system UI language detection for the default "follow system" language |
| Observability | `tracing` + `tracing-subscriber` + `tracing-appender` | `0.1` / `0.3` / `0.2` | Local logs (never record body text, credentials, or the clipboard, [Network and privacy](design/quality.md#network-privacy)) |
| External converter | Pandoc (not bundled, requires ≥ 2.0) | — | Import and Pandoc-format export, invoked with arguments |

<a id="process-and-threading"></a>

## 3. Process and threading model

- **Single process, multiple windows**: each system window is a GPUI window in the same process, and each window has exactly one active document at a time ([Window model](design/workspace.md#window-model)). The application is single-instance; a second launch forwards its arguments to the running instance over an `interprocess` local channel ([Startup restoration](design/product.md#startup-restoration), [Launch arguments and file associations](design/product.md#launch-arguments-file-associations)).
- **Main interaction thread**: this is the GPUI foreground thread, which handles input, layout, and painting. A per-document batch must not occupy it continuously for more than 8 ms; beyond that it yields at a transaction boundary ([Priority and concurrency](design/rendering.md#priority-concurrency)).
- **Background execution**: expensive work other than parsing (math, diagrams, image decoding, directory scanning, search, export, writing saves to disk) runs on GPUI's background executor. Headless crates expose only synchronous functions, cancellation tokens, and scheduling-policy interfaces; `sumi-app` injects the GPUI executors, and headless tests inject a deterministic executor and a controlled clock ([Acceptance principles](design/acceptance.md#acceptance-principles)).
- **External processes**: Pandoc, image upload commands, post-export commands, and custom export commands run as described in [External processes](design/quality.md#external-processes); they come only from user configuration, and a process exit code does not prove the target is valid.
- **No privileged processes**: Sumi runs with the current user's permissions and installs no system services.

<a id="workspace-module-layout"></a>

## 4. Workspace module layout and dependency topology

```mermaid
flowchart BT
    text["sumi-text"]
    syntax["sumi-syntax"]
    document["sumi-document"]
    config["sumi-config"]
    theme["sumi-theme"]
    render["sumi-render"]
    persist["sumi-persist"]
    workspace["sumi-workspace"]
    host["sumi-host"]
    export["sumi-export"]
    spell["sumi-spell"]
    net["sumi-net"]
    editor["sumi-editor"]
    app["sumi-app"]

    syntax --> text
    document --> syntax
    theme --> config
    render --> document
    render --> theme
    persist --> document
    persist --> config
    workspace --> text
    workspace --> config
    export --> render
    export --> host
    spell --> config
    net --> config
    editor --> render
    editor --> spell
    app --> editor
    app --> persist
    app --> workspace
    app --> export
    app --> net
```

### Crate responsibilities and boundary rules

| Crate | Type | Core responsibilities | Dependency constraints |
| --- | --- | --- | --- |
| `sumi-text` | lib | Rope text buffer, LF normalization and recording of the original line endings, Unicode scalar offsets and grapheme boundaries, BOM / encoding detection and transcoding, final-newline property ([Measurement conventions](design/product.md#measurement-conventions), [Save rules](design/document.md#save-rules), [Final newline](design/document.md#final-newline)) | Zero GPUI; unencodable characters MUST produce an error and MUST NOT be silently replaced |
| `sumi-syntax` | lib | The Markdown dialect ([Markdown language and syntax rules](design/document.md#markdown-language-syntax-rules), [Markdown dialect and text positions](design/document.md#markdown-dialect-text-positions)): block parsing precedence, inline markup, extensions, strict mode, incremental reparsing, node identity reuse, markup-text/visual-text mapping primitives, fidelity-preserving serialization | Zero GPUI; depends only on `sumi-text` and pure libraries such as `pulldown-cmark` |
| `sumi-document` | lib | Document records (Document / Block / InlineToken / Selection / ScrollAnchor), the transaction contract, revisions and epochs, dirty determination, undo history ([Undo, redo, and history](design/editing.md#undo-redo-history)), editing-command semantics (Enter / Backspace / Tab / interactive syntax conversion / table commands, [Input routing and block-level editing rules](design/editing.md#input-routing-block-level-editing-rules), [Table editing](design/editing.md#table-editing)), outline / table of contents / footnote / word-count indexes ([Outline, table of contents, references, and statistics](design/workspace.md#outline-table-contents-references-statistics)), document find and replace ([Document find](design/workspace.md#document-find), [Replace](design/workspace.md#replace)) | Zero GPUI; the deterministic text vectors MUST be executable headlessly at this layer |
| `sumi-config` | lib | Default settings ([First launch and default settings](design/product.md#first-launch-default-settings)), Preferences and advanced configuration, setting precedence ([Setting precedence](design/product.md#setting-precedence)), file-level settings, keymaps, settings migration ([Settings storage and migration](design/document.md#settings-storage-migration)), user data directory layout ([Installation and directories](design/product.md#installation-directories)) | Zero GPUI; normalized into an effective settings object on read |
| `sumi-theme` | lib | Theme JSON schema (UI color tokens + body typography / layout tokens), the five built-in themes and bundled fonts, user overrides, dark-mode theme switching, body max-width breakpoints, compiling CSS for HTML export ([Visual system, themes, and responsive rules](design/interface.md#visual-system-themes-responsive-rules), [Themes and user styles](design/settings.md#themes-user-styles)) | Zero GPUI; `sumi-app` maps the tokens onto the `gpui-component` theme |
| `sumi-render` | lib | Derived rendering: RaTeX math and the numbering/macro layer, merman and `flow` / `sequence` diagrams, code-highlighting tokens, the HTML safe-subset element tree, image path resolution; task identity, priorities and concurrency limits, the 64 MiB presentation cache, cancellation and cleanup ([Initial, incremental, and derived rendering](design/rendering.md#initial-incremental-derived-rendering), [Asynchronous tasks, caching, and rendering barriers](design/rendering.md#asynchronous-tasks-caching-rendering-barriers), [Math design](design/rendering.md#math-design) and the diagram, HTML, and image chapters that follow it) | Zero GPUI; outputs SVG / vector display lists / token ranges and holds no view instances |
| `sumi-persist` | lib | Explicit save flow, atomic writes, disk baseline, autosave, draft backup and recovery, external-modification checks, manifest-based cleanup of temporary resources ([Saving, autosave, recovery, and external conflicts](design/workspace.md#saving-autosave-recovery-external-conflicts), [Cancellation and cleanup](design/rendering.md#cancellation-cleanup)) | Zero GPUI; accesses files only through the host capability boundary |
| `sumi-workspace` | lib | Workspace, file tree and file list scanning, filtering and sorting, recent items, file watching, create / rename / copy / move / delete, `.textbundle` / `.textpack`, the Quick Open index, workspace full-text search ([File library, workspace, and file-system operations](design/workspace.md#file-library-workspace-file-system-operations), [Quick Open](design/workspace.md#quick-open), [Workspace content search](design/workspace.md#workspace-content-search)) | Zero GPUI; resource budgets per [Resource budgets](design/quality.md#resource-budgets) |
| `sumi-host` | lib | Platform capability adapters: single instance and argument forwarding, file associations and jump lists, opening externally and revealing in the file manager, submitting to platform printing, running external processes (UTF-8 code page on Windows), Pandoc detection; the typed request / response / error contract of the [Logical host capabilities](design/workspace.md#logical-host-capabilities) | Zero GPUI; platform implementations are isolated under `src/platform/{windows,macos,linux}/` |
| `sumi-export` | lib | Export profile model, HTML construction, headless paged layout (`parley`), `krilla` PDF, image export, PDF for printing, Pandoc native generation and invocation, custom commands, import ([Export, printing, and format capabilities](design/export.md#export-printing-format-capabilities), [Import](design/workspace.md#import), [Import mapping](design/document.md#import-mapping), [Export dialects](design/document.md#export-dialects)) | Zero GPUI; reads only frozen document snapshots |
| `sumi-spell` | lib | `spellbook` dictionary loading, the bundled English dictionary, on-demand dictionary downloads, the user dictionary, automatic language detection ([Spell checking and dictionaries](design/settings.md#spell-checking-dictionaries)) | Zero GPUI |
| `sumi-net` | lib | Checking GitHub Releases for updates (with optional pre-releases), installer download and SHA-256 verification, downloading spelling dictionaries and upload tools ([Welcome, updates, and help](design/product.md#welcome-updates-help), [Network and privacy](design/quality.md#network-privacy)) | Zero GPUI; all network behavior is gated by settings switches and never reads document content |
| `sumi-editor` | lib | GPUI editing surfaces: Live Preview block views and inline decorations, markup expansion, selection and caret painting, IME, dedicated editing surfaces (code / math / HTML / table / image), the Source Code Mode surface, lazy loading of visible regions and scroll anchors ([editing specification](design/editing.md)) | Depends on `gpui-kit`; only routes input and presents, calling `sumi-document` for editing semantics |
| `sumi-app` | bin | Composition root: windows and single instance, shell layout, overlay layering, command registration and menus / shortcuts, feature slices, the multi-window same-document sync hub, internationalization and help documents | Depends on all crates; feature slices MUST NOT import each other's internals |

<a id="ui-architecture"></a>

## 5. UI layer structure (`sumi-app` and `sumi-editor`)

`sumi-app` uses **Shell + vertical feature slices**:

```text
crates/sumi-app/src/
├── main.rs                  # Entry: Windows GUI subsystem marker, delegates to bootstrap
├── bootstrap.rs             # Single instance and argument forwarding, settings loading, theme and font registration, GPUI executor injection
├── commands/                # Command registry (commands and shortcuts spec): command IDs, enablement conditions, menu tree, default and custom shortcuts
├── sync/                    # Multi-window same-document sync hub: incremental broadcast and 500 ms full-text compensation
├── shell/
│   ├── window.rs            # Window root view: sidebar column + title area—content viewport—status bar column
│   ├── chrome.rs            # Classic / Unibody window styles, AppMenuBar, TitleBar
│   ├── layers.rs            # Overlay layering and modal input blocking
│   ├── responsive.rs        # Responsive breakpoints and scroll-anchor preservation
│   └── notifications.rs     # Notification banners, save-failure banner, zoom indicator
└── features/                # Each feature domain owns its Entities, input state, and scroll handles
    ├── sidebar/             # Tab area, file tree, file list, outline, workspace search, bottom bar
    ├── status_bar/          # Mode toggles, word-count popover, spelling popover
    ├── find_bar/            # Find and replace bar
    ├── quick_open/          # Quick Open
    ├── file_menu/           # File Menu Panel of the Unibody style
    ├── outline_float/       # Floating outline
    ├── editor_toolbar/      # Editor toolbar
    ├── preferences/         # Preferences window
    ├── file_settings/       # File Settings window
    ├── export/              # Export settings and progress
    ├── welcome/             # Welcome page (UI language) and update window
    └── recovery/            # Draft recovery and external-modification prompts
```

Constraints:

1. **Local state stays private**: inputs, expansion state, search terms, scroll handles, and local popovers belong to the GPUI `Entity` of their feature slice; the root view does not accumulate cross-feature fields and does not maintain a global modal enum.
2. **Command-driven**: menus, context menus, the toolbar, shortcuts, and status bar buttons only dispatch command IDs; command handlers call the single business entry point of the corresponding headless crate.
3. **Isolated body editing surface**: `sumi-editor` neither reads nor writes files and does not access settings storage; it receives only the document session, effective settings, and a theme snapshot, and emits transaction requests and view events.
4. **Derived results committed by identity**: views accept only derived results that passed identity validation; unchanged blocks keep their view identity, media loading state, and dedicated editor instances ([Local update rules](design/rendering.md#local-update-rules)).

<a id="core-subsystems"></a>

## 6. Core subsystems

<a id="document-core"></a>

### 6.1 Document core (`sumi-text` / `sumi-syntax` / `sumi-document`)

- Each open document session holds `documentId`, `epoch`, `revision`, the rope text, the block index, `FileInfo`, `DiskBaseline`, and recovery state ([Authoritative state](design/document.md#authoritative-state), [Core records](design/document.md#core-records)).
- Transactions commit in the fixed order "validate baseline → normalize edit ranges → apply text changes → update parse structure → compute selection mapping → record history → mark derived invalidation → publish commit event"; if any step fails, no partial result is committed ([Transaction contract](design/document.md#transaction-contract)).
- Parsing uses `pulldown-cmark`'s offset-carrying event stream as the lexical basis; Sumi is responsible for dialect extensions, block parsing precedence, incremental reparsing until container boundaries stabilize, node identity reuse, and fidelity-preserving serialization that writes unedited ranges back as their original text slices ([Parsing, serialization, and text fidelity](design/document.md#parsing-serialization-text-fidelity)). The dialect contract is defined by the specification and the parsing library is only a means of implementation; where `pulldown-cmark` conflicts with the specification, the Sumi layer overrides it.
- Editing commands (Enter, Backspace / Delete, Tab, interactive syntax conversion, auto-pairing, table operations) are implemented in `sumi-document` as pure functions that take the text, selection, and effective settings and return a transaction; the view layer only routes keyboard, IME, and pointer events to these commands.

<a id="rendering-pipeline"></a>

### 6.2 Derived rendering and task scheduling (`sumi-render` / `sumi-editor`)

- Rendering has five readiness stages that can each be awaited separately: text available, model valid, base view committed, visible-region resources stable, and export resources stable ([Rendering stages](design/rendering.md#rendering-stages)).
- The dirty queue is deduplicated by (document ID, epoch, node ID, scope), with a normal period of 200 ms and 500 ms in busy mode; layout measures before it mutates, and at most one layout batch is committed per frame ([Unified scheduling](design/rendering.md#unified-scheduling)). GPUI's frame callback is the "visible frame".
- Expensive math / diagram tasks run at most 2 per document and 4 per application, image decoding at 4, and directory reads at 8; cache keys include the renderer kind, normalized input, dialect / macros / options, font-metrics version, theme revision, and display mode; the global presentation cache is 64 MiB with least-recently-used eviction ([Priority and concurrency](design/rendering.md#priority-concurrency), [Cache keys](design/rendering.md#cache-keys)).
- `sumi-render` produces GPUI-independent results (SVG, vector display lists, token ranges, HTML element trees); `sumi-editor` converts them into GPUI elements and lazily creates dedicated editor instances in the visible region ([Lazy loading and unloading](design/editing.md#lazy-loading-unloading)).
- Export and editing share `sumi-render`'s derived results and cache rules, but export evaluates independently from a frozen snapshot and the export theme ([Save and export barriers](design/rendering.md#save-export-barriers)).

<a id="editing-surfaces"></a>

### 6.3 Editing surfaces (`sumi-editor`)

- **Live Preview**: GPUI views are built per block; markup expands when the caret enters syntax and collapses when it leaves; bidirectional position mapping follows the affinity rules ([Markup-text and visual-text mapping](design/document.md#markup-text-visual-text-mapping), [Selection, cursor, and markup expansion](design/editing.md#selection-cursor-markup-expansion)). Text input and composition input arrive through GPUI's platform input handler (marked text / composition ranges) and do not enter the authoritative text before they are committed ([IME composition](design/editing.md#ime-composition)).
- **Code blocks and Source Code Mode**: use `gpui-component`'s code-editor input component (rope + tree-sitter + syntect highlighting), configured with line numbers, soft wrap, bracket closing, search, and Markdown list continuation ([Dedicated editing surfaces and full markup-text mode](design/editing.md#dedicated-editing-surfaces-full-markup-text)); see [A5](#a5).
- **Math, HTML, tables, images**: each is an independent input surface that commits into the same document revision and logical position system, with undo scoped per [Markup-text mode history](design/editing.md#markup-text-mode-history).
- **Surface switching**: the current surface MUST be committed before switching and hidden only after the commit succeeds; if the new surface fails to initialize, the old surface and selection are restored ([Surface switching](design/editing.md#surface-switching)).

<a id="workspace-and-persistence"></a>

### 6.4 Workspace and persistence (`sumi-workspace` / `sumi-persist`)

- Saves are written via a same-directory temporary file → `sync_all` → atomic replace; `DiskBaseline` determines consistency by content hash, and a modification time alone cannot prove consistency ([Core records](design/document.md#core-records), [Saving, autosave, recovery, and external conflicts](design/workspace.md#saving-autosave-recovery-external-conflicts)).
- The save barrier only requires editing-surface text to be committed and the model to agree with the text; the export barrier additionally waits for visual resources ([Content-ready barriers](design/document.md#content-ready-barriers)).
- Draft backup is always on and stored in the user data directory; cleanup only touches files that are recorded in a manifest, live in an application-managed directory, and are not referenced by a current task ([Cancellation and cleanup](design/rendering.md#cancellation-cleanup)).
- File watching is based on `notify` with event sequence numbers; `.textpack` does not participate in external-modification detection ([Directory and archive containers](design/document.md#directory-archive-containers)).
- Containers: `sumi-workspace` owns the `.textbundle` / `.textpack` formats; `sumi-persist` owns the session and save flow and reaches the formats through its `ContainerIo` trait, which `sumi-app` implements on top of `sumi-workspace` (the DAG has no `sumi-persist` → `sumi-workspace` edge). A container session's document path is the container; the body member is read and written atomically; `.textpack` is extracted into a `TempRegistry` job under the application temporary directory and repacked over the archive with an atomic replace. The disk baseline is the body member's for `.textbundle` (external-modification checks compare the body) and the archive's for `.textpack` (recorded only; never reported as modified).

<a id="multi-window-sync"></a>

### 6.5 Multi-window sync (`sumi-app/sync`)

When the same document is open in several windows, each window holds its own document session and undo stack. The focused window is the edit source: its committed transactions are broadcast as incremental messages (document identity, source window, edit content) over typed in-process channels, and the other windows replay them as transactions whose origin is "window sync"; a 500 ms debounced full-text sync compensates, and when an increment cannot be applied the full text wins ([Multiple windows and synchronization](design/workspace.md#multiple-windows-synchronization)). Sync transactions do not trigger duplicate saves, and each window keeps its own selection and scroll position.

<a id="host-capabilities"></a>

### 6.6 Host capability boundary (`sumi-host`)

The [Logical host capabilities](design/workspace.md#logical-host-capabilities) (open, save, watch, read attachments, read/write settings, export, cancel tasks, window operations, open externally) are implemented in-process as a typed Rust API rather than cross-process IPC, but authorization and data validation are not skipped. Every response carries a `requestId`, success data or a stable error code, a localizable `messageKey`, `retryable`, and any necessary details; unknown requests, malformed fields, and invalid senders are always rejected ([Errors and subscriptions](design/workspace.md#errors-subscriptions)).

<a id="settings-and-themes"></a>

### 6.7 Settings, themes, and internationalization (`sumi-config` / `sumi-theme`)

- Setting precedence is fixed as: product defaults → global Preferences (including the advanced configuration file) → current file settings → temporary session state; there is no workspace-level settings layer ([Setting precedence](design/product.md#setting-precedence)).
- Preferences and advanced configuration live in the user data directory: `conf/conf.user.json` (JSON with comments allowed), with missing keys falling back to the bundled `conf.default.json`; a one-time migration runs by version number on upgrade ([Settings storage and migration](design/document.md#settings-storage-migration)).
- Themes are JSON files containing `gpui-component` UI color tokens and Sumi body typography / layout tokens; see [A1](#a1) for user override files and precedence. The five built-in themes are Clean (default), Midnight, Paper, Folio, and Journal; the bundled fonts are Open Sans, PT Serif, Vollkorn, Merriweather, and Lato (all OFL-licensed).
- The UI language follows the system by default, and all strings come from `rust-i18n` localized resources; a language change takes effect after restart ([Internationalization](design/quality.md#internationalization)). Language packs are completed progressively along the version roadmap (see [Versioning and releases](release.md#versioned-roadmap)).

<a id="export-pipeline"></a>

### 6.8 Export and printing (`sumi-export`)

Export first runs the same text-commit barrier as saving, freezes the latest revision on success, and then waits for code styling, math, diagrams, images, fonts, and other resources with a 30-second deadline ([Save and export barriers](design/rendering.md#save-export-barriers)). Built-in formats (PDF, HTML, unstyled HTML, image) are rendered by Sumi: HTML is generated from the document structure with CSS compiled from the theme tokens; PDF, image, and printing share the `parley` paged layout result and are output through `krilla`, `tiny-skia` / `resvg`, and the platform print service respectively ([A7](#a7)). Pandoc formats are produced by Sumi generating Pandoc native and invoking Pandoc with arguments; custom commands come only from user configuration.

<a id="online-services"></a>

### 6.9 Online services (`sumi-net`)

Network behavior is limited to what [Network and privacy](design/quality.md#network-privacy) lists: automatic update checks (on by default, reading the project's GitHub Releases, optionally including pre-releases) and on-demand downloads of spelling dictionaries (from a public Hunspell dictionary repository) and upload tools. Sumi has no trial, no license activation, and no project-operated servers, and sends no usage statistics or crash reports. Remote images and embedded resources in documents are loaded directly by the editor as the specification requires and do not go through `sumi-net`.

<a id="design-adaptations"></a>

## 7. Design adaptations

A few mechanisms in the product specification assume browser / Electron technology and cannot be implemented as-is in GPUI. The table below is the **only allowed** list of adaptations; specification sections mark them with "Stack adaptation (A#)" and link here. Any behavior not listed here MUST be implemented exactly as specified. A new adaptation requires changing this table first and stating its impact on user-observable behavior.

| ID | Mechanism in the specification | Sumi implementation | Impact on observable behavior |
| --- | --- | --- | --- |
| <a id="a1"></a>A1 | CSS themes, `base.user.css`, `<theme name>.user.css`, theme CSS variables (sidebar width, `--blur-text-color`, diagram themes and options) | JSON theme files `themes/<theme-id>.json` (Zed / `gpui-component` style) containing UI color tokens and body typography / layout tokens; user overrides `themes/base.user.json` and `themes/<theme-id>.user.json`; CSS variables become theme tokens (such as `sidebar.width`, `focus.blurText`, `diagram.*`); CSS is compiled from the tokens for HTML export | Theme precedence and the layout and breakpoints of the five built-in themes are unchanged; user overrides can only change presentation. User styles are written in JSON instead of CSS (existing CSS user styles are not read) |
| <a id="a2"></a>A2 | Advanced configuration `flags` (Chromium launch arguments) and the debug-port restriction | Removed; the rest of `conf.user.json` is unchanged | No Chromium arguments can be configured |
| <a id="a3"></a>A3 | MathJax (TeX input, SVG output, AMS, xypic, MathML) | RaTeX provides KaTeX-compatible layout and SVG; Sumi implements automatic numbering, `\label` / `\ref` / `\eqref` / `\tag` / `\notag`, document-level macro definitions, the alias table, and the physics macro set on top | **Deviation**: xypic commutative diagrams are not supported; a visible diagnostic is shown and the source text is kept. Assistive technology reads spoken text generated from the TeX source instead of MathML |
| <a id="a4"></a>A4 | mermaid.js, flowchart.js, js-sequence-diagrams | `merman` (Mermaid 11.x syntax, deterministic layout, SVG, hand-drawn style); `flow` and `sequence` are native Sumi Rust ports accepting the same syntax and themes | Diagram layout details follow merman; the supported syntax set and the error and security rules in the specification are unchanged |
| <a id="a5"></a>A5 | CodeMirror (code blocks, Source Code Mode) | `gpui-component` code-editor input component; syntect + two-face highlighting covers about 110 modes; tree-sitter grammars for Markdown Source Code Mode and language-aware indentation | **Deviation**: for languages without a tree-sitter grammar, "auto indent" falls back to keeping / adjusting the previous line's indentation (at brackets in brace languages; languages whose blocks have no brackets, such as YAML and Ruby, are left as written). Grammars exist for Rust, JavaScript, TypeScript/TSX, JSON, CSS, C, C++, Java, Go, Python, Shell, HTML; **Deviation**: the two-face grammar build used with `fancy-regex` has no PowerShell grammar, so PowerShell code blocks are recognized (aliases `ps1`, `pwsh`, `ps`) but not highlighted |
| <a id="a6"></a>A6 | Raw HTML rendered by the browser DOM; embedded playback of iframe, video, and audio | Native GPUI HTML safe-subset rendering (the tags and attributes the specification allows, sanitized at parse time); iframe, video, and audio show a placeholder card (source address + "Open externally") | **Deviation**: embedded content does not play inside the body. Reason: on Windows a WebView cannot be clipped or overdrawn by the GPUI scene |
| <a id="a7"></a>A7 | PDF generation, printing, and image screenshots by the browser print engine | `parley` headless paged layout → `krilla` writes the PDF (searchable text, heading bookmarks, metadata, paper size, margins, header/footer variables, page breaks at top-level headings); printing = generating the same PDF and submitting it to the platform print service / system print dialog; image export rasterizes the same layout result; theme print styles become theme tokens | Pagination details follow Sumi's layout engine; profile fields and defaults are unchanged |
| <a id="a8"></a>A8 | Chromium's built-in Hunspell spell checking | `spellbook` (pure Rust, Hunspell-dictionary compatible); en_US and en_GB bundled, other dictionaries downloaded on demand; user dictionary; `whatlang` language detection; the Source Code Mode underlines are text decorations of the gpui-component code editor (its spell-checker interface is drawn only in plain inputs) | The repository's Breton, Danish, Galician, Armenian, Interlingua, Latin, Mongolian, Nepali, and Turkish dictionaries cannot be loaded by the locked `spellbook` version and are not offered |
| <a id="a9"></a>A9 | Electron native menus, system scrollbars, custom-drawn title area | Windows / Linux Classic style: system title bar + a menu bar drawn with `gpui-component` `AppMenuBar` (Alt mnemonics, `autoHideMenuBar`); macOS: a native application menu generated from the same command table; Unibody style: `gpui-component` `TitleBar`; scrollbars are drawn by GPUI in the same position | Menu semantics, order, and shortcuts are unchanged; in the Classic style the menu bar is drawn inside the client area, so the top edge of the content viewport and sidebar becomes the bottom edge of the menu bar |
| <a id="a10"></a>A10 | Electron multi-format clipboard | The GPUI clipboard handles plain text and images, `arboard` handles the HTML rich-text flavor; HTML → Markdown is parsed and sanitized with `html5ever` | None |
| <a id="a11"></a>A11 | Bundled `rg` executable, browser regex engine | ripgrep library crates (`ignore`, `grep-searcher`) search in-process with a matcher wrapping `fancy-regex`; document find also uses `fancy-regex` | The regex contract ([Regular-expression contract](design/workspace.md#regular-expression-contract)) is unchanged |
| <a id="a12"></a>A12 | Electron single-instance lock and argument forwarding | Single-instance lock + `interprocess` local socket / named pipe | None |
| <a id="a13"></a>A13 | Electron auto-updater | `sumi-net` downloads the installer and verifies SHA-256; on Windows NSIS installs silently and then restarts | None |
| <a id="a14"></a>A14 | In-process crash-reporting component of the editor | No crash-upload component is bundled; only local crash logs are written | None (the specification does not send by default either) |
| <a id="a15"></a>A15 | Preferences, File Settings, and the welcome page implemented as web pages | GPUI windows / panels built from `gpui-component` (setting, form, dialog, and others) | Groups, field order, and responsive breakpoints are unchanged |
| <a id="a16"></a>A16 | Browser input events (composition / beforeinput, etc.) | GPUI platform input handler (marked text and composition ranges); input events in the specification are restated as platform-neutral composition start / update / commit / cancel | None |
| <a id="a17"></a>A17 | MathML generated by MathJax for "Copy as MathML" | `pulldown-latex` converts the same TeX source to MathML | None |
| <a id="a18"></a>A18 | macOS document versions provided by Electron (Browse All Versions / Revert To) | The `sumi-host` macOS platform layer connects to NSFileVersion through `objc2-foundation` | None |
| <a id="a19"></a>A19 | Chromium Developer Tools, "Inspect Element" | Opens the GPUI interface inspector (`gpui-kit` `inspector` feature) when debugging is enabled; otherwise the menu items are disabled | Release builds do not provide the inspector by default |
| <a id="a20"></a>A20 | Web icon font | An SVG icon set distributed with the application (`gpui-component` `Icon` + GPUI Kit assets, plus Sumi's own icons) | Size and color rules are unchanged |
| <a id="a21"></a>A21 | Electron main process and cross-process IPC for host capabilities (open, save, backup, watch, export) | An in-process host layer: the [Logical host capabilities](design/workspace.md#logical-host-capabilities) are a typed Rust API (`sumi-host` contract, file access through the `sumi-persist` / `sumi-workspace` file-system boundaries) instead of IPC messages | None: request identity, validation and the error contract are unchanged |
| <a id="a22"></a>A22 | CSS `text-align: justify` for theme body text (Folio) | GPUI text layout aligns left, center or right only; in the editor justified bodies are laid out left-aligned. Exported HTML keeps `text-align: justify` from the theme CSS | **Deviation**: Folio paragraphs are not justified in Live Preview and Source Code Mode |
| <a id="a23"></a>A23 | Submitting the print PDF to the platform print service / system print dialog | The workspace forbids `unsafe` code, so Sumi does not call the platform print APIs; the paged print PDF is written to the temporary directory and opened in the system default PDF viewer, whose print dialog decides printer, paper, range and copies. The status banner says the document was handed to the viewer, never that it was printed | **Deviation**: printing takes one more step (Print in the viewer) |
| <a id="a24"></a>A24 | Whole-window zoom by the browser page zoom (Electron `webContents` zoom factor) | GPUI has no runtime override of the device scale factor. Zoom scales the window rem size (the `gpui-component` UI font size, which every rem-based control metric follows); Sumi's own interface metrics are given in rems (menu bar, sidebar, status bar, find bar, Quick Open), and the editor body lays out as if the window were `1 / zoom` as wide and scales its font size, width and padding by the zoom | Hairline borders, scrollbars and a few fixed-pixel `gpui-component` details keep their size; everything else scales with the fixed zoom levels |
| <a id="a25"></a>A25 | Focus Mode in Source Code Mode dims all text except the current line (`--blur-text-color` applied through CodeMirror) | The Source Code Mode editor (`gpui-component` code editor, [A5](#a5)) has no per-line foreground hook that does not re-parse the whole document on every caret move; Focus Mode dims nothing there. In Live Preview, code blocks keep only the current line's color as specified | **Deviation**: Source Code Mode shows no Focus Mode dimming |
| <a id="a26"></a>A26 | Electron window and app APIs behind "Always on Top" and the system emoji panel | GPUI has no API to keep a window on top, and opens the system emoji panel on macOS only. Calling the platform APIs directly needs `unsafe` code, which the workspace forbids, so these entries are left out of the menus until GPUI offers them | **Deviation**: "View → Always on Top" and the "unpin" button of the Unibody title area do not exist on any platform; "Edit → Emoji" exists on macOS only (on Windows, Win+. opens the system panel) |

<a id="ecosystem-reuse"></a>

## 8. Open-source ecosystem reuse

| Capability area | Reused open-source projects | Sumi's own thin layer |
| --- | --- | --- |
| Windows, rendering, controls, accessibility | GPUI + GPUI Kit (`gpui-base`, `gpui-component`) | Shell layout, overlay layering, theme token mapping |
| Text and parsing | `ropey`, `unicode-segmentation`, `unicode-normalization`, `emojis`, `pulldown-cmark`, `encoding_rs`, `chardetng` | Dialect extensions, incremental reparsing, node identity, fidelity-preserving serialization |
| Editing surfaces | `gpui-base` text host and IME, `gpui-component` code editor | Live Preview block views, markup expansion, dedicated surface switching |
| Math and diagrams | RaTeX, merman, `pulldown-latex` | Numbering / reference / macro layer, native `flow` / `sequence` ports |
| Code highlighting | `syntect` + `two-face`, tree-sitter grammars | Language registry and aliases ([Languages and aliases](design/editing.md#languages-aliases)) |
| Search and files | `ignore`, `grep-searcher`, `fancy-regex`, `notify`, `trash`, `zip` | Budget control, sorting, container reading and writing |
| Export | `parley`, `fontique`, `krilla`, `resvg`, `tiny-skia`, `skrifa`, `image`, `html5ever`, Pandoc | Paged layout, export profiles, and Pandoc native generation |
| Spelling | `spellbook`, `whatlang` | Dictionary management and the user dictionary |
| Platform integration | `interprocess`, `arboard`, `directories`, `ureq`, `objc2` | Single-instance forwarding, the host capability contract, updates |
| Observability and internationalization | The `tracing` family, `rust-i18n` | Log redaction |

<a id="key-decisions"></a>

## 9. Key decision record

| Date | Decision | Rationale |
| --- | --- | --- |
| 2026-10-19 | Draw everything with GPUI where possible and reuse GPUI Kit controls; a WebView never handles editing | Themes, zoom, selection, input methods, and performance have a single implementation |
| 2026-10-19 | Themes use Zed-style JSON; CSS themes are not interpreted ([A1](#a1)) | A CSS-subset interpreter conflicts with GPUI's native styling system |
| 2026-10-20 | RaTeX for math, merman for diagrams, a native safe subset for HTML blocks, tree-sitter for code indentation ([A3](#a3), [A6](#a6)) | Stay GPUI-native without a JS engine or WebView |
| 2026-10-20 | Classic style keeps the system title bar and draws the menu bar; Source Code Mode reuses the GPUI Kit editor; sidebar search uses the ripgrep library crates ([A5](#a5), [A9](#a9), [A11](#a11)) | GPUI has no Electron-style native menu; reuse mature implementations |
| 2026-12-04 | Lock the stack: Rust 1.100.0, `gpui-kit =0.12.0` (`gpui-pre =0.3.15`), all controls from `gpui-component` | One dependency pins the matching GPUI snapshot, with components, testing, and accessibility included |
| 2026-12-04 | Built-in PDF / printing / image export use Sumi's own `parley` + `krilla` layout ([A7](#a7)) | Searchable, bookmarked PDFs without bundling a browser |
| 2026-12-04 | Spell checking uses `spellbook` ([A8](#a8)) | Consistent cross-platform behavior, Hunspell dictionary compatibility, and on-demand downloads |
| 2026-12-04 | The project license is Apache-2.0 | A permissive license consistent with GPUI Kit |
| 2026-12-04 | Mermaid flowcharts use merman's ELK layout (`merman-elk-layered`, EPL-2.0) as an unmodified dependency ([A4](#a4)) | The diagram spec requires `elk` layout; binary releases ship its EPL-2.0 notice and source link with the third-party notices |
| 2026-12-04 | Remove commercial-software design such as trial, license activation, official / domestic servers, and anonymous usage information; updates check the project's GitHub Releases instead | An open-source project has no licensing gate and sends no data to project servers |
| 2026-12-04 | Split the specification by topic into documents under `docs/design/`, each using local numbering and semantic anchors | Easier independent maintenance and referencing, without depending on the original single-file chapter numbers |
