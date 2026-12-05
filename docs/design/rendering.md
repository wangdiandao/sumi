# Rendering pipeline, math, diagrams, HTML, and images

English | [中文](rendering.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [system architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="initial-incremental-derived-rendering"></a>

## 1. Initial, incremental, and derived rendering

<a id="rendering-stages"></a>

### 1.1 Rendering stages

Rendering is divided into five independent readiness stages: text available, model valid, base view committed, resources in the current visible area stable, and all resources required for export stable. Each stage MUST be separately awaitable, cancellable, and able to report errors.

The initial open sequence is: read and record file attributes → full-document parse → create lightweight block views → restore logical selection and scroll → initialize visible dedicated editors → render visible math/diagrams/media → update outline and statistics. Expensive off-screen work is deferred, but the user can always immediately edit ordinary text that has already been committed.

<a id="incremental-flow"></a>

### 1.2 Incremental flow

After each input is committed, the affected nodes are added to the dirty set. The queue key is document ID, epoch, node ID, and scope; scope is one of inline, block structure, layout, and derived resources.

Before a transaction commits, the minimal structural parse needed to maintain block-tree invariants MUST be completed; the dirty queue MUST NOT become an excuse for delaying the commit of authoritative text or node relationships. After commit, the queue is only responsible for the current revision's inline decorations, layout, visual patches, and dependent rendering; it does not regenerate the same content edit or history record.

The queue flow is fixed: take the current batch → filter out stale tasks → merge scopes of the same node → capture selection → read the committed markup text and block graph → compute derived parse results and the minimal view patch → confirm the revision is still valid → commit derived state and view → map selection → schedule affected resources. If new content normalization or a structural conversion is found to be needed, it MUST be performed through the explicit content-transaction entry point; text MUST NOT be silently changed during a view refresh.

Dirty tasks added during processing MUST be left for the next batch; the shared queue MUST NOT be cleared wholesale at the end.

<a id="local-update-rules"></a>

### 1.3 Local update rules

An ordinary text change in a leaf block updates only the necessary text and markup decorations within that leaf block. Unchanged blocks keep their view identity, media loading state, dedicated editor instances, and selection anchors.

When comparing old and new structures, runtime focus, selection, loading state, and animation properties are ignored, but document attributes, link targets, image paths, math source text, and task checked state MUST NOT be ignored.

When a block type changes, the minimal legal container is replaced, an old-to-new text position mapping is built, and consumed markup offsets are subtracted from the selection. Node splits, merges, and deletions MUST update the outline and reference dependencies at the same time.

<a id="unified-scheduling"></a>

### 1.4 Unified scheduling

The ordinary syntax-decoration queue period is 200 ms, or 500 ms in busy mode; the next period starts after the previous batch completes. Explicit commands, Enter structural conversions, and the save barrier MAY request immediate processing without waiting for the period.

Layout follows measure-phase-first, mutate-phase-after, with at most one layout batch committed per display frame. Platforms without a display-frame callback use a 16 ms fallback schedule, but final behavior is still determined by visible frames.

<a id="derived-invalidation-scope"></a>

### 1.5 Derived invalidation scope

| Change | MUST invalidate | MUST preserve |
|---|---|---|
| Ordinary text | Current leaf inline, word count, search hits | Unrelated blocks and dedicated editor instances |
| Heading text/level | Current block, outline, TOC, anchors | History of other paragraphs |
| Reference/footnote definition | The definition and references depending on that key | Other keys |
| Math macros/numbering | Formulas depending on the macro or affected by subsequent numbering | Original formula text, selection |
| Diagram text/theme | The corresponding diagram or diagrams affected by the theme | Code text and history |
| Font size/zoom/sidebar width | Layout, media sizes, necessary reflow | Document content and dirty |
| Document switch | All tasks of the old epoch | Committed draft backups |
| Export theme | Presentation of the export snapshot | Current editing theme and scroll |

<a id="committing-asynchronous-results"></a>

### 1.6 Committing asynchronous results

Each task records documentId, epoch, nodeId, nodeRevision, themeRevision, rendererKind, and a cancellation token. On completion it MUST re-check all identities and that the target still exists. Any mismatched result is marked stale and its resources released; it does not enter the view.

Cancelling a pending timer and cancelling running work are two separate actions. When the underlying computation cannot be aborted, its result MUST still be prevented from committing, and controllable resources reclaimed.

<a id="save-export-barriers"></a>

### 1.7 Save and export barriers

The save barrier waits for text commit and model consistency; it waits at most 2 seconds for composition input and 5 seconds for other local commits. On timeout it stays in the document and indicates the unfinished surface; it does not save a half-finished result.

Export and print first run the same text-commit barrier as save: at most 2 seconds for composition input and at most 5 seconds for other local surface commits; on failure the task is aborted and editing state preserved. Only after success is the latest revision frozen, and only then does waiting begin for code styling, math, diagrams, image decoding, fonts, and permitted embedded resources. The resource-preparation deadline is counted from the successful freeze and is 30 seconds; the user MAY cancel or choose "Continue and keep error placeholders", and content MUST NOT be omitted without notice. Rendering errors and timeouts are all listed in the export diagnostics.

<a id="asynchronous-tasks-caching-rendering-barriers"></a>

## 2. Asynchronous tasks, caching, and rendering barriers

<a id="task-states"></a>

### 2.1 Task states

The states are fixed as idle, scheduled, running, ready, error, cancelled, and stale. Each node may have one valid-version task at a time; old versions MAY continue running but MUST NOT commit.

A task result contains identity, state, presentation object, diagnostics, dependency set, logical size, and the list of created resources. ready MAY only be set after the result has been validated and committed, never when it has merely been queued on a timer.

<a id="priority-concurrency"></a>

### 2.2 Priority and concurrency

Priority: actively edited block → visible blocks → preload blocks around the visible area → export snapshot → other off-screen blocks. After the user actively starts an export, the export task's priority is raised without blocking current input.

Expensive math/diagram tasks are limited to 2 concurrent per document and 4 per application; image decoding concurrency is 4; directory reading concurrency is 8. Each document's batch processing MUST NOT occupy the main interaction thread for more than 8 ms continuously; beyond that it yields at a transaction boundary.

<a id="cache-keys"></a>

### 2.3 Cache keys

Cache keys MUST include renderer kind, normalized input, dialect/macros/options, font-metrics version, theme revision, and display mode. Math numbering–related results also include a digest of the numbering environment; images include the canonical path and file version.

Only reusable pure presentation results are cached; editable component instances are not cached for cross-document use. The global presentation cache budget is 64 MiB with least-recently-used eviction; current active tasks and displayed results do not disappear immediately due to cache eviction.

<a id="cancellation-cleanup"></a>

### 2.4 Cancellation and cleanup

The task owner is responsible for timers, idle callbacks, subtasks, listeners, temporary files, and presentation objects. Cancellation MUST be idempotent. Each task releases temporary resources it no longer uses within 1 second of reaching a terminal state; temporary resources left behind by a process crash are cleaned up at the next launch according to the application manifest.

Cleanup MAY only touch files that are recorded in the manifest, located in an application-managed directory, and not referenced by a current job; it MUST NOT recursively delete by guessed paths.

<a id="error-presentation"></a>

### 2.5 Error presentation

Syntax errors keep the user's input and show a short diagnostic with the exact text range next to the block. When a previous successful preview exists it MAY be shown, but a "Preview not updated" state MUST be added; an old result MUST NOT pass itself off as the current text.

If dependency initialization has not completed in 5 seconds a loading notice is shown; failure at 10 seconds enters a retryable state. At most one retry is automatic; after that only user actions are accepted. The single-node render timeout defaults to 5 seconds; when macro expansion or embed loading has a stricter budget, the stricter value applies.

<a id="math-design"></a>

## 3. Math design

<a id="supported-capabilities"></a>

### 3.1 Supported capabilities

Formula input is a TeX math expression, rendered as SVG. It MUST support fractions, radicals, superscripts/subscripts, sums/integrals, matrices, cases, aligned, gathered, Greek letters, common mathematical symbols, font styles, color, labels and references, as well as AMS environments, textmacros, and xypic commutative diagrams; other extension packages (such as chemistry `\ce`, mathtools, braket, cancel, physics, etc.) are loaded locally on demand. The physics package is off by default; before enabling it, a notice states that it redefines commands such as `\div` and `\Re`. Macros are defined in TeX text with `\newcommand` and similar, and take effect within the current document.

> **Stack adaptation ([A3](../architecture.md#a3)):** Math typesetting uses RaTeX (KaTeX-compatible layout, SVG output) instead of MathJax; numbering, `\label`/`\ref`/`\eqref`/`\tag`/`\notag`, per-document macros, the alias table, and the physics macro set are implemented by Sumi on top of it, and extension packages are bundled local macro sets. xypic commutative diagrams are not supported: a visible diagnostic is shown and the source text kept (recorded deviation).

Macros MUST NOT access files, the network, system commands, or application objects. The single-formula input buffer limit is about 10 KiB (10240 characters); beyond it the text is kept and an error shown.

The math module MUST be available offline after installation. "Edit → Math Tools → Refresh All Math" re-renders all formulas in the document.

<a id="inline-math"></a>

### 3.2 Inline math

Inline math is aligned on the baseline, and the default math font size matches the body text. When the caret enters, the dollar delimiters and TeX text are expanded, and a preview is shown at a position that does not cover the current line. Editing text keeps document selection semantics; individual paths in the rendered vector are not treated as editable text.

Double-clicking a formula enters its TeX range; arrow keys can move across a formula from before or after it. The copy menu offers "Copy as MathML", "Copy as TeX", and copy as image. The setting "When copying/exporting as unstyled HTML" chooses between outputting rendered SVG (default) or LaTeX source.

> **Stack adaptation ([A17](../architecture.md#a17)):** RaTeX does not generate MathML, so "Copy as MathML" uses a separate TeX→MathML conversion of the same source with `pulldown-latex`; the menu-item requirement is unchanged.

<a id="block-math"></a>

### 3.3 Block math

Block math is centered, and wide formulas scroll horizontally within the block. When editing, a monospace multi-line TeX input area is shown above the formula with the preview kept below; the block's top-right corner provides a numbering tag input (written as `\tag{}`). The input area collapses after leaving edit mode.

After a change, the preview starts after a 100 ms trailing debounce. Continuous input cancels tasks not yet started; a task already running commits only if the revision still matches. When math dependencies are not ready for the first formula, the original TeX and a loading state are shown; an unexplained blank MUST NOT be shown.

<a id="numbering-references"></a>

### 3.4 Numbering and references

Automatic numbering is off by default. The options are fixed as "None", "All display math", and "Numbered environments", persisted as the enums none, all, and ams. "Numbered environments" numbers only unstarred environments such as equation, align, gather, and multline; standalone `$$` formulas are not numbered automatically; starred environments and `notag` do not consume an automatic number. Numbers start at 1 in document order. An explicit tag replaces the displayed number and does not automatically consume a sequence number; for the same label the first definition wins, and duplicate definitions show a diagnostic. All modes allow explicit tag and label, and ref/eqref return the corresponding number or the explicit tag text.

References use TeX's label/ref/eqref semantics; after a preceding formula, the numbering mode, or a label changes, all affected subsequent formulas and references are recomputed. The number sits to the right of the formula area; in narrow windows it sits below the formula on the right, never covering the expression.

<a id="caching-batching"></a>

### 3.5 Caching and batching

In the initial visible area, at most 8 formulas MAY synchronously produce lightweight placeholders or existing cached results; expensive conversions follow the task concurrency limits. A batch of more than 30 formulas yields once before starting; it yields after processing at most 60 formulas or 8 ms of continuous work, whichever comes first.

The cache MUST include the TeX, display mode, macro environment, numbering environment, font size, and font version. A numbering change MUST NOT reuse an old result matched only by text.

<a id="errors-export"></a>

### 3.6 Errors and export

A parse failure shows a diagnostic at the corresponding line and column; when the last successful result is kept, a "Preview not updated" notice is added. Leaving edit mode does not delete erroneous TeX, and saving the Markdown is always allowed.

Export uses vector math and accessible text descriptions by default. A formula that cannot be converted blocks completion in strict export; after the user explicitly chooses tolerance, it is output as the original TeX with an error marker, and the diagnostic is kept in the export result.

> **Stack adaptation ([A3](../architecture.md#a3)):** Accessible text descriptions are derived from the TeX source rather than provided by generated MathML (recorded deviation); both export outputs, vector (SVG) math and LaTeX source, stay unchanged.

<a id="diagram-design"></a>

## 4. Diagram design

<a id="syntax-entry-points-supported-set"></a>

### 4.1 Syntax entry points and supported set

Diagrams are enabled by the code-fence language; the language identifier is case-insensitive and must be turned on in Preferences "Markdown → Diagrams" (off by default). Three kinds of input are supported: `mermaid` text diagrams, `sequence` sequence descriptions, and `flow` flow descriptions.

`mermaid` uses 11.x syntax capabilities and supports types including flowchart/graph (including elk layout), sequenceDiagram, classDiagram, stateDiagram/stateDiagram-v2, erDiagram, gantt, pie, journey, gitGraph, requirementDiagram, C4, mindmap, timeline, sankey, quadrantChart, xychart, block, packet, kanban, architecture, radar, and treemap. An unrecognized diagram type shows an error and MUST NOT be wrongly rendered as another type.

> **Stack adaptation ([A4](../architecture.md#a4)):** `mermaid` is parsed and laid out by merman (Mermaid 11.x syntax, deterministic layout, SVG output, hand-drawn style from its rough renderer) instead of mermaid.js; `flow` (flowchart.js) and `sequence` (js-sequence-diagrams) are Sumi's native Rust ports that accept the same syntax and provide the simple/hand themes.

When the diagram feature is off, all of the above fences are displayed and saved as ordinary code blocks; enabling the feature does not change document text.

<a id="editing-preview"></a>

### 4.2 Editing and preview

An unfocused diagram block shows the generated result; when focus enters, a code input area is shown above with the preview kept below. The diagram context menu can copy, save as image, or delete.

After the code changes there is a 200 ms trailing debounce; saving text does not wait for diagram results.

<a id="layout-theme"></a>

### 4.3 Layout and theme

By default a diagram is horizontally centered with a maximum width equal to the body content width; it keeps its aspect ratio and does not clip text. Over-wide diagrams scroll horizontally within the block.

Diagram appearance is controlled by the current theme's diagram tokens: `diagram.mermaidTheme` (mermaid theme name, formerly `--mermaid-theme`), `diagram.mermaidSequenceNumbers` (automatic numbering in sequence diagrams, formerly `--mermaid-sequence-numbers`), `diagram.mermaidFlowchartCurve` (flowchart edge curve, formerly `--mermaid-flowchart-curve`), Gantt margins, and so on (`diagram.mermaidGantt.*`); `sequence` uses the `simple` theme by default, and a theme can switch it to the hand-drawn style with `diagram.sequenceTheme: hand` (formerly `--sequence-theme: hand`). mermaid runs at the strict security level.

> **Stack adaptation ([A1](../architecture.md#a1)):** CSS variables become `diagram.*` tokens in JSON theme files and can be overridden by `themes/base.user.json` and `themes/<theme-id>.user.json`, with the same precedence as [Style precedence](interface.md#style-precedence); overrides only change presentation.

<a id="resource-budget-errors"></a>

### 4.4 Resource budget and errors

Errors are shown inside the diagram block and the code is kept. When the last successful diagram is kept, it is explicitly marked stale; while the current line is being typed, the error is shown after the debounce rather than flashing on every character.

<a id="security-export"></a>

### 4.5 Security and export

Arbitrary scripts, event handlers, and file access inside diagrams are forbidden; at mermaid's strict security level, click callbacks are not executed.

Export generates results with the export theme and MUST NOT temporarily modify the theme of the page being edited. Vector output is the default for export.

<a id="html-content-embeds-media"></a>

## 5. HTML content, embeds, and media

<a id="safe-preview-model"></a>

### 5.1 Safe preview model

Raw HTML text is document content; the preview is a derived result. Simple inline HTML (such as `<u>`, `<kbd>`, `<span style="color:red">`, `<br>`, `<img>`, `<a>`) is rendered directly in the body; complex HTML blocks are sanitized and rendered in a separate isolated preview area that automatically fits its height. Basic typesetting, tables, semantic inline elements, inline style, images, audio/video, and iframe embeds are allowed; forbidden content is not deleted from the file. Styles in HTML are confined to the current block and cannot affect application menus, the file list, or security prompts.

> **Stack adaptation ([A6](../architecture.md#a6)):** The original sandboxed iframe (srcdoc) is replaced by a native GPUI safe-subset renderer: HTML is sanitized at parse time against the [Allowed tags and attributes](#allowed-tags-attributes) allowlist, and in-block styles apply only to that block's drawing area. iframe, video, and audio show a placeholder card (source URL/title with an "Open externally" action), because a WebView cannot be clipped or overdrawn inside the GPUI scene on Windows (recorded deviation).

<a id="allowed-tags-attributes"></a>

### 5.2 Allowed tags and attributes

Allowed tag set: p, div, span, br, hr, h1–h6, blockquote, pre, code, em, strong, b, i, del, s, u, sup, sub, mark, kbd, samp, small, ul, ol, li, dl, dt, dd, table, thead, tbody, tfoot, tr, th, td, caption, figure, figcaption, a, img, audio, video, source, track, details, summary, iframe.

Allowed global attributes: class, id, title, lang, dir, role, style, and ARIA attributes. Media allow src, alt, width, height, controls, poster; links allow href/title; tables allow colspan/rowspan for display inside HTML blocks. Relative paths of media and `<track>` are resolved against the document directory.

<a id="html-editing"></a>

### 5.3 HTML editing

Entering edit mode shows a multi-line code surface, and the preview keeps its placeholder size. Changes only update the raw text and dirty state; the preview is regenerated after the input debounce. On exit the current text is committed; on error the original text is kept.

When edit mode is closed, the file is switched, or the block is deleted, all frames and media listeners of that block are cancelled.

> **Stack adaptation ([A6](../architecture.md#a6)):** In the current version, "all frames and media listeners" means the block's render tasks, remote resource loads, and placeholder-card subscriptions, with the same cancellation rule; once embedded playback is enabled the rule applies equally to frames and media listeners.

<a id="iframe-embeds"></a>

### 5.4 iframe embeds

Users can directly paste iframe embed code provided by websites (such as video sites); Live Preview loads it directly and adjusts its height to the content. Parent–child messages of application-generated local preview frames MUST verify the real sender; stale or forged height-measurement messages MUST NOT modify other blocks.

> **Stack adaptation ([A6](../architecture.md#a6)):** The loading and height-measurement rules here apply when a future version enables embedded playback. In the current version, pasted iframe code is saved verbatim as document content and Live Preview shows a placeholder card (the `src` origin and `title`, keeping the known aspect ratio); "Open externally" hands it to the system default browser via a user action, without loading remote content or running embedded scripts.

<a id="media"></a>

### 5.5 Media

`<video>`/`<audio>` show controls by default and do not autoplay; the video context menu offers play/pause.

Images, video posters, and frames all keep their known aspect ratio; after loading, the scroll anchor corrects the position so the insertion point does not jump. Remote images are loaded directly when the document is opened (stated in the privacy policy).

> **Stack adaptation ([A6](../architecture.md#a6)):** Controls, no autoplay, and the play/pause menu apply when a future version enables embedded playback; in the current version `<video>`/`<audio>` show a placeholder card (source and poster/title, keeping the known aspect ratio), never autoplay, and "Open externally" hands them to the system default application. Images still load directly.

<a id="images-attachments-uploads"></a>

## 6. Images, attachments, and uploads

<a id="inserting-images"></a>

### 6.1 Inserting images

Supported: "Format → Image → Insert Image" (Primary+Shift+I), "Insert Local Images…", pasting a bitmap, dragging in local images, and typing an image link.

Insertion behavior is determined by the Preferences option "When Insert Images…", a single choice:

| Option | Behavior |
|---|---|
| No special operation (default) | Keep the original path reference; a pasted bitmap (with no original file) is saved to the image cache folder in the application user-data directory, named `image-<timestamp>.png` |
| Copy to current folder (`./`) | Copy to the document's directory |
| Copy to `./assets` folder | Copy to the `assets` directory next to the document |
| Copy to `./${filename}.assets` folder | Copy to a resource directory named after the document |
| Upload image | Upload with the upload service configured in [Image upload](#image-upload) and insert the returned URL |
| Copy to custom path | The user fills in a directory template, default `./${filename}` |

Additional options: "Apply above rules to local images" (on by default), "Apply above rules to online images" (off by default; when on, remote images are downloaded first), "Use relative path if possible" (off by default), "Add `./` for relative path" (off by default; depends on the previous option), "Auto escape image URL when insert" (off by default), and "Allow auto upload images according to YAML settings" (off by default). For an untitled document, under rules that depend on the document directory, images are first stored in a temporary location and processed by the rule after the first save.

At the file level, the image copy-target key in YAML can override the global rule (see [File-level extension metadata keys](document.md#file-level-extension-metadata-keys)); the menu "Format → Image → When Insert Local Images…" offers: Copy Image to Folder…, Upload, Use Image Root Path…, which write into the current file's front matter.

<a id="path-resolution-priority"></a>

### 6.2 Path resolution priority

Resource resolution order: absolute path/URL → the image root-path key in the file metadata ([File-level extension metadata keys](document.md#file-level-extension-metadata-keys)) → the document's directory. The workspace root does not take part in resolution and MUST NOT silently change the meaning of existing relative links.

URL encoding in a reference is decoded only once; file names containing spaces, #, %, and Chinese characters MUST keep their correct meaning.

<a id="image-operations"></a>

### 6.3 Image operations

The image context menu and "Format → Image" include: Open Image Location, Open in Browser, Copy Image Content, Copy to (current rule directory), Copy Image to…, Move to (current rule directory), Rename or Move Image to…, Upload Image, Zoom Image, Switch Image Syntax (Markdown/HTML), Delete Image, Delete Image File. Batch commands: Copy All Images to…, Move All Images to…, Upload All Local Images, Reload All Images; and "Global Image Settings…" (opens the Preferences image page).

The zoom menu is fixed at 25/33/50/67/80/100/150/200%, plus a "Smart" zoom computed from the screen pixel ratio. Choosing one immediately converts the image to HTML form and writes `style="zoom:X%"`; choosing 100% removes that style.

Delete Image only removes the reference; "Delete Image File" moves the file on disk to the recycle bin after a separate confirmation.

<a id="image-task-transactions"></a>

### 6.4 Image task transactions

Copy, move, and upload commit document reference changes only after the resource has been successfully produced; on I/O failure the original reference is restored, leaving no half-written new path. After a successful operation, one Undo restores the document reference.

<a id="image-upload"></a>

### 6.5 Image upload

Upload is off by default ("Image Uploader" is "None"). Available upload services:

| Platform | Options |
|---|---|
| Windows/Linux | PicGo-Core (command line; the application can download and install it with one click), PicList, custom command; PicGo (app) appears only with the Simplified Chinese UI or when already selected |
| macOS | Additionally iPic, uPic, Picsee, PicGo (app) |

Custom commands and command-line upload tools are executed in a shell as `command + escaped list of image paths`; URLs starting with `http(s)://`, `ftp://`, or `file://` are extracted from the last few lines of standard output and replace the corresponding images in order. PicGo/PicList app mode submits the path list through a local HTTP interface; if the app is not running it is launched first and the request retried.

The settings page provides "Validate Image Uploader Options" (uploads a test image and shows the result), uploader download and instruction links, and Open Config File. A confirmation prompt is shown before local image paths are handed to a third-party upload tool for the first time. On upload failure the local reference is kept and the command output shown.

<a id="security-boundary-external-commands"></a>

### 6.6 Security boundary for external commands

Upload commands, commands run after export, and custom export commands are all explicitly entered by the user in Preferences; document content and front matter cannot create or modify them. Opening or previewing a document never automatically executes any external command.

<a id="creating-following-links"></a>

### 6.7 Creating and following links

"Format → Hyperlink" (Primary+K) inserts a link using the current selection as visible text; running it again inside a link edits the original target. "Hyperlink Actions" offers Open Link and Copy Link Address.

In Live Preview an ordinary click only moves the text selection; Primary+click follows the link. All open actions MUST be initiated by a user event; document rendering and mouseover MUST NOT follow links automatically.

- `#anchor`: locates within the current document per [Heading index and anchors](workspace.md#heading-index-anchors).
- Relative path or local file path: resolved against the document directory; Markdown files open in the application, other types are handed to the system default application.
- `http/https`, `mailto`: handed to the system default browser/mail application.
