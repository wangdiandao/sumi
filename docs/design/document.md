# Document model, Markdown dialect, and file formats

English | [中文](document.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [System architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="logical-document-model-data-contracts"></a>

## 1. Logical document model and data contracts

<a id="authoritative-state"></a>

### 1.1 Authoritative state

The authoritative content is a Markdown text buffer with normalized line endings, together with its committed version. The block tree, inline tokens, visual results, outline, word count, and search hits are all structures derived from that text and bound to its version. A user edit first becomes a text transaction; committing the transaction updates node relationships and derived invalidation ranges in the same step.

A view MAY briefly hold IME composition text or the text of a dedicated surface being edited, but that text MUST be committed before saving, switching, or exporting. View structures can never be the only persisted form of the document.

Every document has: a document ID, a session epoch, a revision number, a text buffer, a block index, file attributes, editing state, a disk baseline, and recovery state.

<a id="core-records"></a>

### 1.2 Core records

| Record | Required fields | Constraints |
|---|---|---|
| Document | documentId, epoch, revision, text, roots, nodes, fileInfo, diskBaseline | revision increases monotonically; epoch changes when the document is reloaded |
| Block | nodeId, type, parentId, children, textRange, attributes, revision | IDs are unique within a session; unchanged blocks keep their IDs |
| InlineToken | kind, rawRange, contentRange, attributes, children | Ranges belong to the containing leaf block and cannot exceed the document |
| FileInfo | canonicalPath, encoding, bom, lineEnding, finalNewline, readOnly | No path means an untitled document |
| DiskBaseline | byteHash, size, modifiedTime, fileIdentity | The hash decides content equality; a timestamp alone cannot prove equality |
| TextEdit | start, end, replacement | Half-open range; multiple edits MUST NOT overlap |
| Selection | surface, anchor, focus, direction, affinity | Every position can be mapped back to logical text |
| ScrollAnchor | nodeId, textOffset, viewportOffset, horizontalOffset | If the node disappears, restore at the adjacent logical position |
| Diagnostic | code, severity, range, messageKey, details | Holds no executable code |

The ID generation algorithm is free, but IDs MUST be unique, never reused, and stable across serialization; heading text, file names, or array indices MUST NOT be used as permanent node IDs.

<a id="block-types"></a>

### 1.3 Block types

The following MUST be supported: paragraph, headings levels 1–6, blockquote, callout, ordered list, unordered list, task list, list item, fenced code, indented code block, table, table row, table cell, block math, HTML block, document metadata, reference definition, footnote definition, thematic break (horizontal rule), table of contents, and empty editing placeholder.

List items, table rows, and table cells are structural child nodes. Inline types include plain text, emphasis, strong, strikethrough, code, link, reference link, image, Emoji, inline math, inline HTML, hard line break, soft line break, and footnote reference; highlight and subscript/superscript are enabled according to settings.

<a id="document-invariants"></a>

### 1.4 Document invariants

1. Live nodes are unique, the tree is acyclic, roots are ordered, and parent/child relationships agree with each other.
2. Every node's text range belongs to the current revision; range mappings cannot go out of bounds.
3. Temporary controls, tooltips, selection decorations, and placeholder images never enter the document text.
4. One text transaction updates the authoritative text, node graph, selection mapping, history, and dirty state together.
5. After a node is deleted, its asynchronous results cannot recreate the old node.
6. Document position conversion MUST NOT split a grapheme cluster or a surrogate pair.
7. Showing/hiding markup, switching themes, scrolling, and moving focus produce no document modification.
8. Uncommitted IME composition MUST be handled explicitly and cannot be silently discarded when switching files.
9. The actual file content and the session text each have their own version; a single "saved" boolean cannot replace the full state.
10. dirty is always determined by whether the current logical content and file output attributes are equivalent to the last successfully written snapshot; a different revision number alone cannot mark the document unsaved. New edits made during a save keep the document dirty unless they are equivalent to the written snapshot.

<a id="transaction-contract"></a>

### 1.5 Transaction contract

A transaction MUST contain a transaction ID, document ID, epoch, baseRevision, origin, an ordered set of TextEdits, the set of inverse edits, the selection before and after, the scroll anchor before and after, a timestamp, and a merge key.

origin is fixed to one of: typing, IME composition, command, paste, drop, markup-text edit, window sync, recovery, disk reload. Window sync never sends the same transaction back; recovery and disk reload establish clear history boundaries.

The commit order is: validate the baseline → normalize edit ranges → apply text changes → update the parse structure → compute the selection mapping → record history → mark derived invalidation → publish the commit event. If any validation fails, no partial result is committed.

<a id="markdown-language-syntax-rules"></a>

## 2. Markdown language and syntax rules

<a id="base-dialect"></a>

### 2.1 Base dialect

The base syntax follows CommonMark 0.31.2 rules for blocks, inlines, escapes, entities, lists, and links; it adds tables, task lists, strikethrough, and autolinks, and then the math, footnote, table-of-contents, callout, and metadata extensions defined in this specification. Standard names here denote the document syntax contract and do not prescribe an implementation library.

The following explicit rules take precedence over the base syntax: front-of-file metadata, `[toc]`, math delimiters, callouts, and the optional highlight/subscript/superscript. Syntax from an extension that is not enabled MUST be kept as ordinary Markdown/text and never deleted.

<a id="block-parsing-precedence"></a>

### 2.2 Block parsing precedence

From highest to lowest: an already open fence/HTML/math context → front-of-file metadata → fenced code → block math → HTML block → blockquote/callout → list → ATX heading → table candidate → Setext heading/thematic break → reference and footnote definitions → plain paragraph.

Recursive container parsing MUST respect the boundaries of the containing block. Lists, math, and HTML are not interpreted inside fences and code blocks. Interactive shortcuts are only user-input conversion rules and do not change the file parsing specification.

<a id="paragraphs-line-breaks"></a>

### 2.3 Paragraphs and line breaks

A blank line in markup text separates paragraphs. In Live Preview, Enter creates a new paragraph; Shift+Enter creates a single line break (an inline soft break, serialized as one LF). Other parsers need two trailing spaces or `<br/>` to render a line break; existing two-space breaks, backslash hard breaks, and `<br>` keep their original form.

How single line breaks are displayed is controlled by the "Whitespace and Line Breaks" setting: the default is "preserve consecutive whitespace and single line breaks", i.e. a single line break is displayed as a line break in the editor; it can be changed to ignore single line breaks (laid out as a space). "Visible `<br/>`" is on by default. Export/print also preserves single line breaks by default (changeable in settings). These settings affect only layout and export, never the text. There is also "Indent first line of paragraphs" (off by default).

<a id="headings-thematic-breaks"></a>

### 2.4 Headings and thematic breaks

ATX headings of levels 1–6 and Setext level 1/2 headings are supported. Headings produced by new commands are written according to the "Heading style" setting: ATX (default), ATX with closing hashes, Setext, or variable-width Setext. Existing unedited headings are kept verbatim. Closing hashes at the end of a heading are preserved but not shown in the collapsed view. Primary+= / Primary+− promote/demote the current heading level.

Three or more valid separator characters on a line form a thematic break according to the base rules. Enter after `---` on the first line of the document creates YAML front matter; when there is no closing line, the editing state is kept and the following body text is not swallowed automatically.

<a id="lists-task-lists"></a>

### 2.5 Lists and task lists

Unordered markers `-`, `+`, `*` are supported; the marker for new lists is set by the "Unordered list" setting, default `-`. Ordered lists support a period or a right parenthesis, and new lists start at `1.` by default; the "Ordered list" setting offers `1. 2. 3.` (default) or `1. 1. 1.`. Displayed list numbers are generated from the start value and the item index, while the markup text keeps the user's numbers.

Task items accept `[ ]`, `[x]`, `[X]`; new tasks are unchecked by default. Clicking the checkbox changes the markup and enters history; changing only the visual state is not allowed. The menu offers "Task Status": Toggle, Mark as Complete, Mark as Incomplete.

The list indentation written on save is set by the "Indent size on save" setting: Auto (default, usually 2), 2, 3, 4, 5, or Tab; "Prettify indentation" is off by default. Pasted content and existing files may use other valid indentation; Tab/Shift+Tab (or Primary+] / Primary+[) change the level according to the semantics of the current list container.

<a id="tables"></a>

### 2.6 Tables

A table has one header row, one delimiter row, and zero or more data rows. Cells do not support nested blocks; they support inline styles, links, code, and inline math.

Colons in the delimiter row select left/center/right alignment; no colon means default alignment. Literal pipes in a cell must be escaped; pipes inside code/math are handled by the syntax they belong to. Extra columns are padded and missing columns are filled with empty cells; data MUST NOT be silently dropped. When exporting HTML, alignment is written as the cell's `text-align` style.

<a id="code"></a>

### 2.7 Code

Backtick and tilde fences are supported. Live Preview offers no interactive creation or dedicated editing for indented code blocks; indented code blocks already in a file are kept as text. New insert commands always create backtick fences.

The first word of the fence info string is the language identifier, matched case-insensitively. An unknown language is displayed as plain-text code and is not a parse error.

<a id="inline-markup"></a>

### 2.8 Inline markup

Supported: `*`/`_` emphasis, `**`/`__` strong, `~~` strikethrough, backtick code, inline/reference links (including the implicit `[text][]`), autolinks (`<URL>` and bare `www.`/URLs; can be turned off with the "Autolink" setting), images, Emoji shortcodes `:name:`, underline `<u>text</u>`, and HTML comments `<!-- -->` (hidden or dimmed in the editor, not output on export). New formatting commands use `*`, `**`, `~~`, `<u>`, and the shortest run of backticks that can safely wrap the content, respectively.

Optional extensions: `==highlight==`, `~subscript~`, `^superscript^`, off by default. Subscript/superscript content MUST be non-empty and cannot span lines; spaces inside must be escaped. When an extension is off, its syntax is kept as plain text.

The attribute syntax `{#id .class key=value}` can be attached after headings and images (e.g. `![](a.png){width=50%}`); it is kept as text and takes part in export.

Delimiter pairing follows the syntactic context and never uses global string replacement. Other inline syntax is not parsed inside code spans.

<a id="links-references-footnotes"></a>

### 2.9 Links, references, and footnotes

Reference labels are matched after trimming leading/trailing whitespace, collapsing runs of whitespace to a single space, and ignoring case. For duplicate definitions the first one wins; later definitions are kept as text.

Footnote syntax is `[^label]` and `[^label]: content`; numbers are generated in the order of first reference in the body; multiple references share one footnote. Unreferenced footnotes are kept in the text.

An undefined reference MUST NOT become an empty string; the original markup is displayed. Internal link targets are generated by the rules of [Outline, table of contents, references, and statistics](workspace.md#outline-table-contents-references-statistics). The "Insert → Link Reference" and "Insert → Footnote" commands create a reference definition and a footnote, respectively.

<a id="math"></a>

### 2.10 Math

Block math uses `$$` on its own line to open and close; when the "Code block math" setting is on, fences with language `math` are accepted as well. When the "LaTeX delimiters" setting is on (default on), `\(...\)` inline and `\[...\]` block math are accepted.

Inline math must be enabled with "Inline math" in Preferences. When enabled, a single `$` delimiter must satisfy: the opener is not followed by whitespace, the closer is not preceded by whitespace, it does not span paragraphs, and the closer is not followed by a decimal digit; a backslash-escaped dollar sign is not a delimiter. The "Use legacy inline math parsing" setting switches to looser compatibility rules; off by default.

`$$...$$` inside a paragraph is laid out as inline math and keeps its double delimiters; it is not implicitly converted into a display block with separate opening and closing lines.

Math content is saved as TeX text; see [Math design](rendering.md#math-design) for capabilities and the security scope.

<a id="table-contents-callouts"></a>

### 2.11 Table of contents and callouts

`[toc]` alone on a line, case-insensitive, generates an in-document table of contents and is written back as `[TOC]`. It includes H1–H6; the displayed text strips visible formatting markup but keeps the text; the TOC itself does not enter the outline. The in-document TOC has no depth setting.

Callouts (GitHub-style alerts, can be turned on/off in settings) use `[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]` alone on the first line of a blockquote; no other text may follow the type, and the title shows the localized default name. Unknown types are kept as ordinary blockquote text.

<a id="file-metadata"></a>

### 2.12 File metadata

YAML front matter is allowed at the start of a file, opened and closed by `---` on its own line. Only scalars, sequences, and mappings are accepted; object construction, custom executable tags, and file inclusion are forbidden.

Fields that affect the application: title and author (export metadata), the image root path and image copy target keys defined in [File-level extension metadata keys](#file-level-extension-metadata-keys), and export-related fields (paper, margins, header/footer, appended HTML, export theme, etc., effective only when "Read and override export settings from YAML" is on; see [Formats and export profiles](export.md#formats-export-profiles)). The File Settings window can additionally write the default code language and line-ending style. Unknown fields are kept but trigger no behavior.

A parse failure keeps the original text and editing continues; it does not block saving. File fields cannot define or execute external commands.

<a id="html-syntax"></a>

### 2.13 HTML syntax

HTML is always kept as text; Live Preview and export each render it according to the security rules of [HTML content, embeds, and media](rendering.md#html-content-embeds-media). Forbidden tags are shown as visible raw markup with a security diagnostic and MUST NOT silently disappear.

<a id="parsing-serialization-text-fidelity"></a>

## 3. Parsing, serialization, and text fidelity

<a id="two-kinds-parsing"></a>

### 3.1 Two kinds of parsing

The first open performs full-text block parsing, inline parsing, and dependency index construction. Ordinary edits perform incremental parsing: first the current leaf block, then expanding to adjacent blocks and parent containers that may be affected.

When a structural boundary is affected, the minimal reparse region MUST cover the containing list/blockquote/table until the parse state before and after is stable; an invalidated container MUST NOT be kept by mistake for the sake of a local update.

<a id="node-identity-reuse"></a>

### 3.2 Node identity reuse

Nodes whose content is unchanged and whose mapped range can be determined keep their IDs. When a block splits into several, the first block containing the original block's starting content keeps the original ID; on merge, the earliest block's ID is kept; removed IDs are permanently invalid.

Moving rows/columns or blocks is a structural command, and moved content keeps its logical IDs. Modifying text alone MUST NOT generate a whole new set of document IDs because of re-layout.

<a id="markup-text-visual-text-mapping"></a>

### 3.3 Markup-text and visual-text mapping

Bidirectional mappings MUST be provided: markup-text position to visual position, visual position to markup-text position, and view selection to logical selection. When an offset meets collapsed markup, affinity decides whether it lands before or after the markup; by default it snaps to the content side.

HTML entities, combining characters, images, math, hard line breaks, and hidden delimiters MUST all be modeled explicitly. The length of the visible string cannot simply be used as a markup-text offset.

<a id="save-rules"></a>

### 3.4 Save rules

Unedited ranges are written out as the original text fragments, preserving fence characters, list markers, blank lines, escape forms, and trailing spaces. Edited syntax regions are normalized according to this specification's creation rules; the whole text MUST NOT be reformatted.

The original file's line-ending style is preserved, and "Edit → Line Endings" can switch the current document between CRLF and LF; new files use the Preferences "Default line ending". The File Settings window can also specify the line-ending style for the current file.

On open, the encoding is determined by BOM/UTF-8, otherwise detected automatically (falling back to UTF-8 when detection confidence is insufficient); "File → Reopen with Encoding" offers Auto, UTF-8, UTF-16 LE/BE, and about 20 legacy code pages (Windows-125x, ISO-8859-x, GB2312/GB18030, Big5, Shift_JIS, EUC-JP/KR, KOI8-R, etc.). An existing BOM is preserved. Characters that cannot be encoded MUST NOT be replaced with question marks while reporting the save as successful.

<a id="final-newline"></a>

### 3.5 Final newline

An opened file keeps its original "has/has no final newline" attribute. The "Edit → Line Endings → Insert Final Newline on Save" toggle controls whether one final newline is added; off by default. An empty file is saved as 0 bytes; when the toggle is on, a non-empty file gets exactly one final newline added, and extra trailing blank lines the user already has are not removed.

<a id="content-ready-barriers"></a>

### 3.6 Content-ready barriers

The save barrier only requires that all editing-surface text is committed and that the model agrees with the text; it does not require math/images to finish rendering. The export barrier additionally waits for the required visual resources. The two MUST be kept separate; a failed network image cannot block saving local Markdown text.

<a id="file-format-language-capability-serialization-contracts"></a>

## 4. File format, language capability, and serialization contracts

<a id="file-level-extension-metadata-keys"></a>

### 4.1 File-level extension metadata keys

To keep the document wording neutral, the fixed prefix of the application-specific keys is given as Unicode code points: P is, in order, `U+0074 U+0079 U+0070 U+006F U+0072 U+0061`. This is the exact character definition of a data key, not an executable expression. Only the exact keys below are accepted; similar suffixes are not accepted, and unknown fields are not treated as commands.

| Key | Type and interpretation |
|---|---|
| P + `-root-url` | String path; the resolution root for relative image paths; a relative value is resolved against the document's directory; inside a container, against the container root |
| P + `-copy-images-to` | String directory template; when a local image is inserted it is copied to this directory, overriding the global "When inserting images" setting; the literal value `upload` means use the configured upload service (macOS additionally accepts `ipic`) |
| P + `-export-*` family | Export-related fields, effective only when "Read and override export settings from YAML" is on |
| title, author | Export metadata |
| Fields written by the File Settings window | Default code language, line-ending style, paper, margins (including top/bottom/left/right), appended head/body content |

Path templates support variables such as `${filename}` (document name without extension). When an untitled file uses a rule that depends on the document directory, the item is first stored in a temporary location and processed after saving. Field parsing does not widen the scope of file access and cannot enable external commands.

<a id="directory-archive-containers"></a>

### 4.2 Directory and archive containers

The directory container extension is `.textbundle`; its standard members are:

```text
Document.textbundle/
  info.json
  text.md
  assets/
    image.png
```

`info.json` written for a new container:

```json
{"version":2,"type":"net.daringfireball.markdown","transient":false,"creatorIdentifier":"<application identifier>"}
```

Other keys in an existing `info.json` are preserved. The body member is `text.md` (or `text.` plus a supported Markdown extension).

`.textpack` is a ZIP container: on open it is extracted into a temporary directory and edited as a `.textbundle`; on save it is recompressed and written back to the original file; extraction rejects path traversal and absolute-path members. `.textpack` does not take part in external modification detection.

On save, attachments in `assets` that are no longer referenced by the body are cleaned up automatically, after first being backed up.

<a id="markdown-dialect-text-positions"></a>

### 4.3 Markdown dialect and text positions

The dialect is based on GitHub Flavored Markdown (tables, strikethrough, task lists, autolinks), plus this specification's math, footnote, table-of-contents, callout, metadata, subscript/superscript, highlight, underline, Emoji, and attribute extensions. "Strict mode" (on by default) parses by a stricter specification (e.g. a space is required after `#` in headings).

Inline math (when enabled) distinguishes currency: `$5` on its own is not math, `$ x$` and `$x $` are not math, `$x$2` is not math, and `\$x$` does not start at the escaped dollar. `$x$` and `$$x$$` within a paragraph are both accepted as inline math, the latter keeping its double delimiters but laid out inline; only `$$` on its own line with separate opening and closing lines is block math.

All text offsets use Unicode scalar values; CRLF input is first mapped to canonical LF while recording the original line-ending style.

<a id="math-capability"></a>

### 4.4 Math capability

Math rendering takes TeX input and produces SVG output. The baseline includes: standard TeX math primitives, AMS math environments, textmacros, visible diagnostics for undefined commands (noundefined), on-demand loading of extensions from local resources (autoload), and xypic commutative-diagram syntax. The physics extension is off by default; when enabled its macro overrides apply and the settings page warns about conflicts. Numbering and references use labels to generate anchor IDs; assistive technology reads spoken text derived from the TeX source.

> **Stack adaptation (A3):** RaTeX (KaTeX-compatible layout, SVG output) replaces MathJax; numbering, `\label`/`\ref`/`\eqref`/`\tag`/`\notag`, per-document macros, aliases, and the physics macro set are implemented by Sumi on top of it. xypic commutative diagrams are not supported: a visible diagnostic is shown and the source is kept; assistive technology reads spoken text derived from the TeX source instead of generated MathML (both recorded deviations). See [System architecture](../architecture.md#a3).

Required environments: equation/equation*, align/align*, gather/gather*, multline/multline*, aligned, alignedat, cases, matrix/pmatrix/bmatrix/Bmatrix/vmatrix/Vmatrix, array. All environments accept the applicable semantics of label/ref/eqref, tag, and notag.

Macros: `newcommand`, `renewcommand`, and `def` are supported; they take effect within the current document in definition order and do not leak into other documents. File, network, and execution primitives are forbidden.

Alias mapping: alef and alefsym → `\aleph`, infin → `\infty`, real → `\Re`, reals → `\mathbb{R}`, natnums → `\mathbb{N}`, Complex → `\mathbb{C}`, empty → `\emptyset`, weierp → `\wp`, larr/rarr/harr/uarr/darr → `\leftarrow`/`\rightarrow`/`\leftrightarrow`/`\uparrow`/`\downarrow` respectively, plus about 80 similar HTML-entity-style aliases. An unknown macro shows the original command name and an error and MUST NOT be silently dropped.

Layout: fraction bars, radical extension, sub/superscripts, and stretchy delimiters follow TeX math layout; they MUST NOT be replaced by concatenated plain text.

<a id="diagram-capability-layout-constraints"></a>

### 4.5 Diagram capability and layout constraints

`mermaid` is parsed and laid out according to the 11.x syntax (types in [Syntax entry points and supported set](rendering.md#syntax-entry-points-supported-set)) and runs at the strict security level; flowchart direction is TB/TD, BT, LR, or RL, default TB. LR/RL only swap the main layout axis and do not change text direction. The layout result of the same stable input MUST NOT change randomly between runs.

The `sequence` language accepts participants, solid/dashed arrows, messages, and Notes, with theme simple (default) or hand. The `flow` language accepts `id=>type: label` and `id->id`, plus conditional yes/no branches; supported types are start/end/operation/inputoutput/condition/subroutine/parallel. Unsupported syntax produces an error and is not guessed as another syntax.

> **Stack adaptation (A4):** `mermaid` is parsed and laid out by merman (Mermaid 11.x syntax, deterministic layout, SVG output); `flow` and `sequence` are implemented by native Rust ports that accept the same syntax, and the hand theme uses merman's hand-drawn (rough) renderer. See [System architecture](../architecture.md#a4).

Diagram colors and fonts follow the theme (theme tokens of [Layout and theme](rendering.md#layout-theme)); this specification fixes no pixel sizes.

> **Stack adaptation (A1):** The former CSS variables become `diagram.*` tokens in the theme JSON. See [System architecture](../architecture.md#a1).

<a id="import-mapping"></a>

### 4.6 Import mapping

Import converts the input format to Markdown via Pandoc and does not modify the input file. Text styles map to emphasis/strong/strikethrough, paragraph styles map to headings, and tables are expanded into two-dimensional cells; objects Pandoc cannot express are handled according to its conversion result.

<a id="export-dialects"></a>

### 4.7 Export dialects

"Markdown (other dialects)" export is generated via Pandoc; the dialect can be Pandoc Markdown, PHP Markdown Extra, MultiMarkdown, CommonMark, GFM, or original Markdown, and hard wrapping, line endings, indentation, ASCII only, reference-style links, footnote position, heading style, and webtex can be configured. Ordinary saving never goes through conversion.

<a id="settings-storage-migration"></a>

### 4.8 Settings storage and migration

Preferences are stored in the application's user data directory; the advanced configuration is `conf.user.json` (JSON, comments allowed), and missing items fall back to `conf.default.json`. On application upgrade, a one-time migration runs by version number (e.g. writing the defaults described in [Settings storage](settings.md#settings-storage) on first install). Settings import/export is not provided.
