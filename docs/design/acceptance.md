# Acceptance matrix and deterministic vectors

English | [中文](acceptance.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, [system architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations, and the [development guide](../development.md#testing-conventions) for testing tiers and how tests are run.

<a id="complete-acceptance-matrix"></a>

## 1. Complete acceptance matrix

<a id="acceptance-principles"></a>

### 1.1 Acceptance principles

Each item asserts, at the same time, whichever of the following apply: text, node model, selection, history, dirty state, visual result, and persistence side effects. A similar-looking screenshot or the mere existence of a file does not count as success.

Acceptance uses fixed documents, fixed settings, and a controlled clock to verify determinism; input methods, on-screen presentation, file watching, and permissions are tested on real systems. Every defect MUST be traceable to an ID in these tables, and a regression case MUST be kept after the fix.

<a id="documents-syntax"></a>

### 1.2 Documents and syntax

| ID | Scenario | Required result |
|---|---|---|
| D01 | Empty document: type/save/reopen | Text identical, an empty file gets no extra newline, selection usable |
| D02 | LF/CRLF/mixed line endings and final newline | Preserved per [Parsing, serialization, and text fidelity](document.md#parsing-serialization-text-fidelity); output exactly right after settings change |
| D03 | BOM and non-UTF-8 encodings | No mojibake; unencodable characters MUST NOT be silently replaced |
| D04 | Headings/quotes/lists/tasks/horizontal rules | File parsing and interactive conversions are semantically consistent; a shortcut conversion can be undone with one Undo |
| D05 | Unclosed fence, math, HTML, YAML | All input preserved; following content is not swallowed |
| D06 | Nested emphasis, escapes, code spans | Token boundaries exact; showing/collapsing does not change the text |
| D07 | Emoji/combining characters/CJK | Cursor movement and deletion do not split grapheme clusters |
| D08 | Unedited round-trip | Unedited fragments, markers, whitespace and attributes preserved |
| D09 | Incremental parsing with container changes | Reparse the minimal valid range; graph acyclic, IDs stable |
| D10 | Extensions not enabled | Kept as text; not silently deleted or executed |

<a id="editing-selection-history"></a>

### 1.3 Editing, selection and history

| ID | Scenario | Required result |
|---|---|---|
| E01 | Enter at the start/middle/end of every block type | Strictly conforms to [Enter rules](editing.md#enter-rules); selection lands in the correct position |
| E02 | Backspace/Delete at structural boundaries | Neighboring blocks are not deleted by mistake; whole-block selection and deletion take two steps |
| E03 | Tab/Shift+Tab in lists/tables/code | A single handler; indentation and navigation correct |
| E04 | Forward/backward cross-block selection | Direction and logical range correct after formatting changes |
| E05 | Entering/leaving a delimiter | 10 ms scheduling is cancelable and causes no dirty state |
| E06 | H3–H6 focus marker | Visible on the next frame after focus; hover does not trigger it by mistake |
| E07 | Chinese Pinyin IME candidates/commit/cancel | No lost characters, no duplicates, the composition node is not destroyed |
| E08 | Japanese/Korean composition and Emoji input | Same guarantees; does not depend on a single IME event order |
| E09 | Typing merge and structural command Undo | Group boundaries and the 3 s/15 s rules exact |
| E10 | New edit after Undo | Old Redo branch invalidated; no stale asynchronous graph written back |
| E11 | Switching modes back and forth | Each entry clears that session's text history; the whole-text change after exit can be undone in Live Preview with one Undo; selection mappable |
| E12 | Pasting rich HTML/plain text/literal text | Commands distinguished correctly; dangerous content not executed |
| E13 | Dragging and dropping files/images/internal moves | Source and target identified correctly; no double operation |
| E14 | Saving while a dedicated surface has uncommitted content | Flush correct; the file contains the latest text |
| E15 | Read-only state | Mutations forbidden, but copy/find/export allowed |
| E16 | Auto-pairing and consecutive fence typing | Pairing, skipping over, and paired deletion consistent; three backticks leave no extra characters |
| E17 | Formatting intent with empty selection and clear formatting | An empty intent does not make the document dirty; objects and link targets are not deleted by mistake |
| E18 | Moving the insertion point or modifying the document while autocomplete is open | A stale candidate does not replace text at the new position |

> **Stack adaptation ([A10](../architecture.md#a10)):** For E12, rich HTML paste reads plain text/images through the GPUI clipboard and the HTML flavor through `arboard`, parses it with html5ever, and converts it to Markdown. HTML is parsed only as data; no scripts, event attributes, or external resource requests are executed. The required result is unchanged.

<a id="rendering-asynchronous-races"></a>

### 1.4 Rendering and asynchronous races

| ID | Scenario | Required result |
|---|---|---|
| R01 | First open of a document with all block types | Lightweight view usable first; visible resources become ready progressively |
| R02 | Editing a single character in a single paragraph | Unrelated blocks and dedicated instances not rebuilt |
| R03 | Enqueueing again while processing | New dirty entries are not cleared or overwritten |
| R04 | Old slow formula / new fast formula | Only the new revision is committed |
| R05 | Deleting a node/switching files while a diagram is running | Old nodes are not resurrected; the new epoch is not polluted |
| R06 | Old renderer finishes after a theme change | Results with the old themeRevision are discarded |
| R07 | Lazy loading of code languages and viewport scrolling | Cache valid; export waits for the required capabilities |
| R08 | Inserting/deleting numbered math/changing macros | All dependent formulas and references invalidated correctly |
| R09 | Diagram syntax error/over limit/timeout | Text kept; explicit error/stale; no infinite wait |
| R10 | Forged/stale iframe height-measurement messages | Rejected; cannot change other blocks |
| R11 | Image size arriving late and load failure | Scroll anchor stable; original reference kept |
| R12 | Zoom | Does not break state ordering or hit regions |

> **Stack adaptation ([A6](../architecture.md#a6)):** For R10, an iframe is presented in Sumi as a placeholder card with an "Open externally" action; no WebView is created and there is no message channel through which embedded content could send height measurements. Acceptance becomes: the placeholder card's height is decided by Sumi itself, and any forged or stale size/message input is rejected and cannot change the layout or text of this block or any other block.
>
> **Stack adaptation ([A3](../architecture.md#a3), [A4](../architecture.md#a4), [A5](../architecture.md#a5)):** In R04 and R08, formulas are rendered by RaTeX, and numbering and macro dependencies are computed and invalidated by Sumi's numbering/label/eqref/macro layer; in R05 and R09, diagrams are rendered by merman and the native ports of flow/sequence; in R07, code highlighting grammars come from syntect/two-face, and language capabilities are loaded on demand and cached. The required results are unchanged.

<a id="tables-derived-content-resources"></a>

### 1.5 Tables, derived content and resources

| ID | Scenario | Required result |
|---|---|---|
| B01 | Adding/deleting/moving table rows and columns and alignment | Selection follows the logical cell; Undo is atomic |
| B02 | TSV/HTML rectangular paste, merged cells | Expansion/unfolding rules explicit; no data lost |
| B03 | Serializing tables containing pipes/code/math | Escaping correct; explicit prettifying does not change semantics |
| B04 | Duplicate headings and level changes | Anchor de-duplication stable; TOC/Outline links correct |
| B05 | Adding/deleting/duplicating reference definitions | Dependencies updated; undefined markers kept |
| B06 | Copying/moving/uploading images | No broken paths; on upload failure the local reference is kept |
| B07 | First save of an untitled document after inserting images | Paths handled according to the insertion rules |
| B08 | Counting body text/code/formulas/selection | Follows [Word and character statistics](workspace.md#word-character-statistics); table-of-contents text not counted twice |

<a id="search-files-recovery"></a>

### 1.6 Search, files and recovery

| ID | Scenario | Required result |
|---|---|---|
| F01 | Document regex, zero-width matches, complex expressions | Advances correctly; no hang |
| F02 | Document changes during Replace All | Stale offsets not used |
| F03 | Fast typing/canceling in Quick Open | Only the latest query kept; matching per [Quick Open](workspace.md#quick-open) |
| F04 | Scanning a large workspace reaches the budget | Background scanning continues after the first batch of 600 files/4000 entries |
| F05 | Watcher rename/create/delete | Re-stat; the final state is not guessed wrong |
| F06 | File tree filter rules and hidden files | Displayed per [Workspace and filtering](workspace.md#workspace-filtering) |
| F07 | Continuing to type while saving; editing then undoing back to the saved content | The unsaved marker agrees with whether the content equals the last written content |
| F08 | Disk full/permissions/drive removed | Save-failure banner; the `.~` temporary copy and current content are not lost |
| F09 | External modification of a file with/without unsaved content | Without: silent reload, undoable; with: ask |
| F10 | Draft backup scheduling | Scheduled after 1000 ms, executed within 10000 ms at the latest; timed backup every 10 minutes |
| F11 | Launch after abnormal exit | Drafts recoverable from the drafts folder |
| F12 | "Recover Unsaved Drafts" button | Opens the drafts folder |
| F13 | Editing the same document in two windows | The focused window emits increments and the other window replays them; consistent after the 500 ms full-text sync |
| F14 | Sync and IME | An in-progress composition is not overwritten by sync |
| F15 | Undoing the last file operation in the file tree | Kept separate from text history |
| F16 | New modifications made while saving on close | If still unsaved, the save decision is presented again |
| F17 | Closing one of the windows of the same document, closing the last window, quitting | Ask to save only at the last window |
| F18 | Closing without saving | File on disk unchanged; draft still recoverable |

> **Stack adaptation ([A11](../architecture.md#a11)):** For F01, document regex is executed by fancy-regex, and workspace search is executed by the ripgrep library crates with the same fancy-regex matcher. When a backtracking expression hits the fancy-regex backtrack limit, the search MUST end with a visible error without modifying the document instead of hanging; the "advances correctly; no hang" requirement is unchanged.

<a id="export-print"></a>

### 1.7 Export and print

| ID | Scenario | Required result |
|---|---|---|
| X01 | HTML/HTML (without styles) | Semantically complete; no editing UI leaks; appended head/body content takes effect |
| X02 | HTML with outline sidebar | Sidebar table-of-contents links correct |
| X03 | PDF headings/long tables/formulas | Pagination, bookmarks, searchable text correct; the page-break-between-top-level-headings option takes effect |
| X04 | Header/footer and custom paper | Variables such as `${pageNo}` substituted correctly; body text not covered |
| X05 | Image export | Width/font size/quality settings take effect; no seams/missing lines |
| X06 | Pandoc format export/import | Prompt when Pandoc is not installed; arguments and extra arguments passed correctly |
| X07 | Custom export and post-export commands | Variable substitution correct; command output shown |
| X08 | Export with previous settings (and overwrite) | Reuses the previous profile and target |
| X09 | Export failure | Old target not damaged |
| X10 | Print handed to the operating system | Status accurate; does not claim printing actually completed |
| X11 | Exporting with uncommitted code/math or composition input | Commit first, then export; stale content not exported |

> **Stack adaptation ([A7](../architecture.md#a7), [A1](../architecture.md#a1)):** In X03 and X04, the PDF is produced by Sumi's paged layout through krilla (searchable text, bookmarks and metadata are written by krilla); in X05, image export rasterizes the same paged layout result; in X10, printing submits the same PDF to the platform print service or system print dialog, and successful handoff only means it was handed to the operating system. In X01 and X02, the styles of themed HTML are compiled from JSON theme tokens, and HTML without styles contains no theme rules. The required results are unchanged.

<a id="interface-timing-security-accessibility"></a>

### 1.8 Interface, timing, security and accessibility

| ID | Scenario | Required result |
|---|---|---|
| U01 | 1280×800, 1440×900, 1920×1080 | Region composition, centered body, and theme max-width breakpoints correct |
| U02 | Width boundaries 500/540/590/680/1000/1270 | Sidebar launch suppression, hiding, title area/status bar shifting left, find bar spanning full width, and status bar floating rules exact |
| U03 | Sidebar dragging, search bar appearing, font changes | Document scroll anchor preserved |
| U04 | All menus at edges, layering | Conforms to the [Overlay layering](interface.md#overlay-layering) layering; not obscured; no click-through |
| U05 | Toolbar overflow and text selection | Collapse order correct; commands act on the original selection |
| U06 | Five themes, font sizes, zoom | Layout stable; content unchanged |
| U07 | Classic/Unibody window styles | Title area, menu entry, and sidebar top region laid out per [Main window and region layout](interface.md#main-window-region-layout) |
| U08 | Draft backup timer | The maximum protection deadline is not postponed indefinitely by continuous typing |
| U09 | Keyboard accessibility | Menus and dialogs keyboard-operable; focus restored |
| U10 | Malicious HTML/file paths | Not executed; no privilege overreach |
| U11 | Network behavior | Consistent with the [Network and privacy](quality.md#network-privacy) table; no network behavior outside that table |
| U12 | Repeatedly opening and closing 100 documents | Tasks/listeners/memory budget conform to [Performance acceptance environment](quality.md#performance-acceptance-environment) |

> **Stack adaptation ([A9](../architecture.md#a9), [A1](../architecture.md#a1)):** For U07, the Classic style is the system-native title bar plus a menu bar drawn below it by gpui-component `AppMenuBar` (macOS uses the system-native menu), and the Unibody style draws its own title area with `TitleBar`; in the Classic style, the top boundary of the content viewport is the bottom edge of the drawn menu bar (the top of the client area when `autoHideMenuBar` is on and the menu bar is hidden). For U06, the five built-in themes are implemented as JSON theme files, user overrides are `base.user.json` and `<theme-id>.user.json`, and the precedence is unchanged.
>
> **Stack adaptation ([A6](../architecture.md#a6), [A13](../architecture.md#a13), [A14](../architecture.md#a14)):** For U10, HTML is presented by the native safe-subset renderer and there is no script execution environment; for U11, update checks are performed by Sumi's own updater, and the application contains no crash-reporting component, so no crash reports are ever sent.

<a id="layout-timing-tolerances"></a>

### 1.9 Layout and timing tolerances

Layout acceptance is performed with the same theme, client area, system scaling and document. It checks whether regions exist, their relative positions and ordering, alignment (for example, the body is horizontally centered in the available area), visibility conditions, breakpoint switching, and layering/occlusion relationships, without pixel-by-pixel comparison; colors, font sizes, shadows and corner radii follow the selected theme and base styles and are not accepted separately.

Each timing measurement is taken at least 30 times, with 5 warm-up runs excluded from the statistics; record min/median/P95/max and the failure rate. Timer logic is verified with a controlled clock, and visible frames are verified on a real display.

If any data loss, unauthorized access, an old task overwriting a new document, silent truncation, or false save success occurs in a test, it is directly judged release-blocking; it cannot be offset by the overall pass rate.

<a id="deterministic-input-operation-result-vectors"></a>

## 2. Deterministic input, operation and result vectors

<a id="vector-execution-conventions"></a>

### 2.1 Vector execution conventions

The examples in this chapter directly form acceptance inputs; no samples need to be downloaded separately. Strings use JSON string notation: `\n` is LF, `\r\n` is CRLF, `|` is the pipe character, and `\uXXXX` is a Unicode character in the data. Code blocks only describe data; their content MUST NOT be executed.

Unless individually overridden: UTF-8 without BOM, final newline off, no autosave, Clean theme, body zoom 100%, diagrams on, no external styles. History is cleared after the document is created; each case runs independently. A selection is a zero-based half-open interval of Unicode scalar values in the marked-up text, `[anchor,focus]`, not byte or visible glyph indices. When Live Preview encounters hidden markers, it maps according to token content; all document output MUST be character-for-character identical to the expected string.

A `KEY` action is a trusted keyboard command, `TYPE` is one ordinary text input, `COMMAND` is a stable command ID, `SET_SELECTION` changes only the selection without modifying history, `WAIT` advances the controlled clock, and `SWITCH` switches the surface. Each step's assertions are executed after this transaction and the necessary local rendering complete; they MUST NOT wait for a later user action to "fix things along the way".

The markup form output by one structural command is locked as: two LFs between ordinary paragraphs, unordered list `- `, ordered list starting at `1. `, task `- [ ] `, new headings in ATX, tables with pipes at both ends and one space on each side of every cell. Existing unedited fragments are not rewritten to satisfy these creation rules.

> **Table escaping in this document:** If a literal pipe character appears inside a table cell in this chapter, it is written as `\|` so that the Markdown table renders correctly; that backslash is only a typesetting escape of this document, not part of the vector data, and MUST be restored to a single `|` when reading the vector. Vectors in code blocks and list items outside tables are not escaped this way.

<a id="ordinary-input-structure-vectors"></a>

### 2.2 Ordinary input and structure vectors

| ID | Initial text and selection | Operation | Exact result and selection |
|---|---|---|---|
| V01 | `"ab"`, `[1,1]` | Enter | `"a\n\nb"`, `[3,3]` |
| V02 | `"ab"`, `[1,1]` | Shift+Enter | `"a\nb"`, `[2,2]`; single line break, still the same paragraph |
| V03 | `"a\n\nb"`, `[3,3]` | Backspace | `"ab"`, `[1,1]` |
| V04 | `"ab"`, `[0,2]` | bold | `"**ab**"`, `[2,4]` |
| V05 | `"**ab**"`, `[2,4]` | bold | `"ab"`, `[0,2]` |
| V06 | `"abcd"`, `[1,3]` | TYPE `"X"` | `"aXd"`, `[2,2]` |
| V07 | `"# ab"`, `[3,3]` | Enter | `"# a\n\nb"`, `[5,5]` |
| V08 | `"# ab"`, `[2,2]` | Enter | `"\n\n# ab"`, `[0,0]`; the empty paragraph in front accepts input |
| V09 | `"# ab"`, `[4,4]` | Enter | `"# ab\n\n"`, `[6,6]` |
| V10 | `"- ab"`, `[3,3]` | Enter | `"- a\n- b"`, `[6,6]` |
| V11 | `"- "`, `[2,2]` | Enter | `""`, `[0,0]`; exits the top-level list |
| V12 | `"- [x] ab"`, `[8,8]` | Enter | `"- [x] ab\n- [ ] "`, `[15,15]` |
| V13 | `"> ab"`, `[4,4]` | Enter | `"> ab\n> \n> "`, `[10,10]`; adds a paragraph inside the quote |
| V14 | `"## ab"`, `[3,3]` | Backspace | `"ab"`, `[0,0]`; converts to an ordinary paragraph |
| V15 | `"A😀é中"`, `[2,2]` | Backspace | `"Aé中"`, `[1,1]`; deleting one Emoji does not break the following combining character |
| V16 | `"Aé中"`, `[3,3]` | Backspace | `"A中"`, `[1,1]`; e is deleted together with the combining accent |
| V17 | `"ab"`, `[1,1]` | TYPE `"("` | `"a(b"`, `[2,2]`; followed by a letter, so no closing character is auto-inserted |
| V18 | `"a "`, `[1,1]` | TYPE `"("` | `"a() "`, `[2,2]`; typing `)` next only skips to `[3,3]` |
| V19 | `"a() "`, `[2,2]` | Backspace while the parentheses are still an auto-pair | `"a "`, `[1,1]` |
| V20 | `"- [ ] A"`, text selection unchanged | Click the task checkbox | `"- [x] A"`; Undo returns to the original byte content |

For each of V01–V20, one additional Undo MUST restore the initial text and selection, and a Redo then yields the same result. The runtime's internal indexing of two-code-unit Emoji MUST NOT affect the scalar positions in this chapter.

<a id="table-mode-history-vectors"></a>

### 2.3 Table, mode and history vectors

The baseline table string is defined as:

```json
{"table":"| A | B |\n| --- | --- |\n| x | y |\n\nz"}
```

- **V21 Enter in the last table row**: With focus at the end of the text x in the first column of the data row, a plain Enter jumps to the z paragraph after the table, does not change the table string, keeps the number of data rows at 1, and MUST NOT silently append an empty row.
- **V22 Explicit row insertion**: Primary+Enter at the same position yields `"| A | B |\n| --- | --- |\n| x | y |\n|  |  |\n\nz"`, with focus in the first cell of the new row. One Undo removes the whole row.
- **V23 Shift+Enter**: Insert a line break after x in the data cell, then TYPE `q`; that cell serializes as `x<br>q`, and the table still has one data row.
- **V24 Tab navigation**: With focus at the end of x, Tab moves to y; Shift+Tab returns to x. The table string is not changed.
- **V25 Mode Undo boundaries**: Initial `"a"`; in Live Preview TYPE `b` to get `"ab"`; enter whole-document markup text and immediately Undo: no change; TYPE `c` to get `"abc"`, Undo gives `"ab"`, Redo gives `"abc"`; after exiting to Live Preview, Undo gives `"ab"`; another Undo gives `"a"`. When text mode is entered again, that surface's history is empty again.
- **V26 Unmodified mode round trip**: With existing Live Preview history, entering whole-document text without changing content and then exiting adds no "whole-text change" transaction; the earlier Live Preview Undo remains valid.
- **V27 Backward selection**: `"abcd"` with selection `[3,1]`, apply italic: text `"a*bc*d"`, selection `[4,2]` stays backward; Undo restores `[3,1]`.
- **V28 Formatting intent with empty selection**: Initial `"ab"` with cursor at 1; bold only sets an intent, and text and dirty state are unchanged; TYPE `X` to get `"a**X**b"`, with the cursor at the content position at the end of X; after moving to another block, continued typing MUST NOT reuse an unconsumed intent.

> **Stack adaptation ([A5](../architecture.md#a5)):** The whole-document markup text surface in V25 and V26 is implemented with the gpui-component `Input` code editor; its surface history MUST still be kept in a separate domain from Live Preview history per [Markup-text mode history](editing.md#markup-text-mode-history). The text, selection and Undo/Redo results of the vectors are unchanged.

<a id="file-byte-compatibility-vectors"></a>

### 2.4 File byte and compatibility vectors

- **V29 Verbatim save**: Input UTF-8 bytes representing `"# A\r\n\r\nB\r\n"`; open, save without editing, and the output bytes are exactly identical.
- **V30 No final newline**: Input `"A"`; after inserting the new text B the output is `"AB"`; an LF MUST NOT be added to an existing file because of the default new-file rules.
- **V31 Final newline set explicitly**: In V30, after the user turns on "Edit → Line Endings → Insert Final Newline on Save", saving yields `"AB\n"`.
- **V32 Image root path**: With the image root path key of [File-level extension metadata keys](document.md#file-level-extension-metadata-keys) set to `./media`, document path `/work/note.md`, and body `![a](p.png)`, the resolved target MUST be `/work/media/p.png`, without falling back to `/work/p.png`.
- **V33 Image copy target**: With the image copy target key of [File-level extension metadata keys](document.md#file-level-extension-metadata-keys) set to `./img`, after inserting the local image `/tmp/a.png` the file is copied to `/work/img/a.png` and a relative path is written into the body; the global "When Inserting Images" setting is overridden by this file.
- **V34 Container round trip**: A directory container holds `info.json`, `text.md` and `assets/p.png`; editing the body changes only the text member, and images that are still referenced remain unchanged.
- **V35 Unreferenced attachments in a container**: In V34, after removing the body's reference to `p.png` and saving, `assets/p.png` is removed (after a backup).
- **V36 Reopen with encoding**: A GB18030-encoded file opened via "Reopen with Encoding → GB18030" displays its content correctly, and saving keeps the original encoding.

<a id="math-diagram-export-vectors"></a>

### 2.5 Math, diagram and export vectors

These vectors lock semantics, numbering, baselines and structure; they do not claim that anti-aliased bytes are identical across operating systems.

| ID | Input/configuration | Exact expectation |
|---|---|---|
| V37 | Inline `$x^2+1$` | A single inline-math object; baseline consistent with adjacent body text; no display equation number |
| V38 | `\frac{1}{2}` in a `$$` block | Fraction laid out vertically, MUST NOT be shown as literal `1/2`; TeX source saved unchanged |
| V39 | AMS numbering; in order, standalone `$$x$$`, equation environment y, equation* environment z, equation environment w | Only y is numbered (1) and w (2); x/z have no automatic number |
| V40 | y of V39 uses `\tag{A}\label{eq:a}` | y shows (A), w automatically (1); eqref(eq:a) shows (A) |
| V41 | `\newcommand{\sq}[1]{#1^2}\sq{x}` | x with superscript 2; macros do not call the system or the network |
| V42 | Unclosed `\frac{1}{` | Source saved; preview error; the failed task is not committed as ready; the error disappears after correction |
| V43 | `flowchart LR\nA[Start] --> B[End]` | 2 nodes, 1 directed edge, A on the left and B on the right, labels complete |
| V44 | `sequenceDiagram\nA->>B: ping\nB-->>A: pong` | Two lifelines, ping before pong, return edge styled differently from the send edge |
| V45 | Diagram A slow task, then B fast task | After B is committed, A finishing MUST NOT overwrite B |
| V46 | Image export with default configuration, body `# A\n\nB` | Output width 640, font size 24; changing the editor font size does not change the output unless "Use theme font size" is selected |
| V47 | HTML (without styles), document `# A\n\n**B**` | body semantics are exactly h1(A), p(strong(B)), containing no toolbar/cursor/selection or theme font rules |
| V48 | Content A being saved; the user changes to B then Undoes back to A | After writing A succeeds, the unsaved marker is cleared |
| V49 | During export the dedicated code surface has uncommitted B while the model is still A | Commit B first, then export; the stale A is not output |
| V50 | PDF with three headings H1/H2/H1 across two pages | Bookmark hierarchy matches heading order and points to the actual heading positions |

> **Stack adaptation ([A3](../architecture.md#a3)):** V37, V38 and V42 are typeset and reported by RaTeX; the automatic numbering, `\tag`, `\label` and eqref of V39 and V40 are computed by Sumi's numbering/label/eqref layer and then rendered by RaTeX; the `\newcommand` of V41 is expanded by Sumi's per-document macro layer without calling the system or the network. The exact expectations of the vectors are unchanged.
>
> **Stack adaptation ([A4](../architecture.md#a4)):** The Mermaid syntax of V43 and V44 is parsed and laid out deterministically by merman; the task identity and commit checks of V45 are guaranteed by Sumi's task scheduling. The exact expectations of the vectors are unchanged.
>
> **Stack adaptation ([A7](../architecture.md#a7), [A1](../architecture.md#a1)):** The image export of V46 rasterizes Sumi's paged layout result, with width and font size taken from the export profile rather than the editor font size; the PDF of V50 is written by krilla, and its bookmarks point to the page and position where each heading actually lands in the layout; the unstyled HTML of V47 contains none of the style rules compiled from JSON theme tokens. The exact expectations of the vectors are unchanged.

<a id="timing-vectors"></a>

### 2.6 Timing vectors

The controlled clock starts at 0; asynchronous renderers complete under the tester's control, and real sleeps are not used instead.

- **T01**: The selection enters token A at t=0 and B at t=5; at t=10 A MUST NOT be committed, at t=15 only B is expanded; document text, history and dirty state are unchanged.
- **T02**: Diagram input is A at t=0 and B at t=150; only at t=350 does the B task start; if A has already started, A may finish but its commit check fails.
- **T03**: With wheel zoom enabled, wheel events fire at t=0, 100, 450 and 550; there are only two leading actions, at 0 and 550; there is no extra trailing action at t=950.
- **T04**: When the backup timer's outer callback has fired but the idle callback has not yet run and the document is switched, the old callback MUST NOT save the new document's content to the old path.
- **T05**: With continuous typing from 0 to 12 seconds, the draft backup MUST NOT be postponed by debouncing until after 12 seconds; the backup starts within 10 seconds at most.
- **T06**: With the same document in two windows, within 500 ms after typing in window 1, the full text of window 2 is identical to window 1.

<a id="interface-layout-vectors"></a>

### 2.7 Interface layout vectors

Fixed client area 1280×800, Classic window style, Clean theme, 100% zoom. Only region relationships are asserted, not pixel values.

- **G01 No sidebar**: The content viewport fills the client area; the status bar floats at the bottom right of the body with a transparent background; the content box is horizontally centered in the viewport, and its width is the theme's maximum width (Clean is at the 860 tier at this width).
- **G02 Sidebar open**: The sidebar sticks to the left and fills the window height, with the content viewport immediately to its right; the content box is centered in the remaining viewport; the sidebar's right edge has a draggable resize handle. At width ≥1270 the status bar still floats.
- **G03 W=900 with sidebar open**: The sidebar takes the narrow-tier width; the status bar is opaque and occupies the bottom of the content viewport; the content box width shrinks to the available width, and no overall horizontal scrolling appears.
- **G04 Launch with W<540**: The last sidebar tab is not restored; after the user explicitly opens it, the sidebar stays docked, with no drawer overlay. At W≤500 an open sidebar is hidden.
- **G05 Sidebar dragging**: A guide line is shown while dragging and the width is committed on release; the width is limited between the minimum width and `W−220`; releasing near the left edge of the window closes the sidebar.
- **G06 Quick Open**: The overlay is horizontally centered in the window (it does not move when the sidebar is toggled), with its top against the top edge of the content viewport.
- **G07 Source Code Mode status bar**: After switching in, the word count/spelling/sidebar buttons are hidden and only the Source Code Mode toggle with a text label remains; the sidebar is temporarily hidden; after exiting everything is restored, with no duplicate scrollbars.
- **G08 Modal dialog**: While shown, other overlays are not interactive; clicking any underlying button MUST NOT trigger an action.
- **G09 Unibody window style**: The title area is to the right of the sidebar and above the body; the top of the sidebar has an extra blank strip across the height of the title area, so that the tab area aligns with the bottom of the title area.

The vectors in this section only constrain region relationships; whether actual screenshots and on-screen latency pass MUST be recorded at release time.

> **Stack adaptation ([A9](../architecture.md#a9)):** In the Windows/Linux Classic style, the menu bar is drawn by gpui-component `AppMenuBar` below the system title bar, at the top of the client area and spanning the full window width. Therefore "client area" and "window height" in G01–G08 refer to the region below the bottom edge of the menu bar: in G01 the content viewport fills the client area below the menu bar, and in G02 the sidebar fills the full height below the menu bar (which is the whole client area when `autoHideMenuBar` is on and the menu bar is hidden). "No duplicate scrollbars" in G07 refers to GPUI-drawn scrollbars: after exiting Source Code Mode, only the single vertical scrollbar of the Live Preview content viewport may exist. The Unibody title area of G09 is drawn by gpui-component `TitleBar`; region relationships are unchanged.
