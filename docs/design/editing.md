# Input, selection, history, and editing surfaces

English | [中文](editing.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [System architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="input-routing-block-level-editing-rules"></a>

## 1. Input routing and block-level editing rules

<a id="input-precedence"></a>

### 1.1 Input precedence

The precedence is fixed: modal dialog → current menu/autocomplete → dedicated code/math/HTML editing surface → Live Preview editing surface → application commands. A key press can be consumed only once, by the highest-precedence active handler.

Global window-close, system accessibility shortcuts, and operating-system IME shortcuts are not intercepted by text editing. Shortcut conflicts are handled by the rules of [Commands, shortcuts, and platform mapping](settings.md#commands-shortcuts-platform-mapping).

<a id="text-input-flow"></a>

### 1.2 Text input flow

Prepare input → capture the logical selection → check read-only and composition state → accept the user's text → create a transaction → update the authoritative text → local parse → selection mapping → local presentation → update word count/outline/dependencies → schedule draft backup and window sync.

Ordinary text appears immediately on the current input surface; local syntax decoration MAY be deferred and merged according to [Complete event timing and animation contract](quality.md#complete-event-timing-animation-contract). Display of all text MUST NOT be uniformly delayed by 200 ms.

<a id="enter-rules"></a>

### 1.3 Enter rules

| Context | Enter | Shift+Enter |
|---|---|---|
| Plain paragraph | Split into two paragraphs at the insertion point | Insert a single line break (one LF) |
| Middle of a heading | The first part stays a heading, the second part becomes a plain paragraph | Do not split the heading |
| Start of a heading | Insert an empty plain paragraph before the heading and move into it | Same as Enter |
| End of a heading | Insert a plain paragraph after it and move into it | Same as Enter |
| Non-empty list item | Split into a new item at the same level; ordered numbering continues; new task is unchecked | Single line break inside the current item |
| Empty list item | If nested, outdent one level; at top level, leave the list as a paragraph | Keep the item and insert a line break |
| Non-empty paragraph in a blockquote | New paragraph inside the blockquote | Single line break in the current blockquote paragraph |
| Empty last paragraph in a blockquote | Exit one blockquote level | Keep a line break inside the blockquote |
| Table cell | Move to the same column in the next row; in the last row, move to the adjacent block below the table without adding a data row | Insert a `<br>` line break in the cell |
| Code block | Insert a line break with the current line's indentation | Insert a line break |
| Math/HTML editing surface | Insert a line break | Insert a line break |
| Whole-block selection of a thematic break/image | Insert an empty plain paragraph after it | Same as Enter |

With a non-collapsed selection, the selected range is first deleted in one transaction, then the corresponding rule applies. Deleting a cross-structure selection MUST keep the minimal valid container.

A plain Enter in the last table row MUST NOT implicitly add a data row. Primary+Enter always explicitly inserts a data row after the current row and is strictly separate from plain Enter. Inserting an empty paragraph before or after any block uses the "Paragraph → Insert Paragraph Above/Below" commands.

<a id="interactive-syntax-conversion"></a>

### 1.4 Interactive syntax conversion

When the user types the following at the start of a plain paragraph, a fixed conversion is triggered:

- `#` to `######` followed by a space: convert to the corresponding heading; the markup takes no visible text content.
- `>` followed by a space: enter a blockquote.
- `-`, `+`, `*` followed by a space: enter an unordered list.
- A number followed by a period or right parenthesis and then a space: enter an ordered list whose start value is the typed number.
- `[ ]` or `[x]` followed by a space at the start of a list item: convert to a task item.
- At least three backticks or tildes plus an optional language, then Enter: create a code block.
- `$$` alone on a line, then Enter: enter block math editing.
- A valid header pipe row, then Enter: create a table, adding the delimiter row and one empty data row.
- `[toc]` alone on a line, then Enter: create a table of contents, keeping a plain paragraph after it.
- `---` on the first line of the file, then Enter: create a metadata editing block and automatically add the closing line.
- Any other valid thematic-break candidate, then Enter: create a thematic break and move to the paragraph after it.

Every automatic conversion MUST be revertible with a single Undo, restoring the pre-conversion text and insertion point; the user must not need several Undos to get the markup back.

<a id="backspace-delete"></a>

### 1.5 Backspace and Delete

- Backspace at the start of a plain paragraph merges into the previous editable text block; if the previous block is a special block that cannot be merged directly, the first Backspace selects it and only the second Backspace deletes it.
- Backspace at the start of a non-empty list item first removes one level of list structure; at top level it becomes a plain paragraph, without deleting body text.
- Backspace in an empty list item follows the Enter exit rule.
- Backspace at the start of a heading converts it to a plain paragraph; it never directly deletes other blocks before it.
- Backspace at the start of the first paragraph of a blockquote exits one blockquote level.
- Backspace in a table cell deletes only text; an empty cell MUST NOT cause Backspace to delete a whole row/table.
- For a wholly selected image, math, diagram, thematic break, or table, Delete removes the whole node as a single transaction.
- Delete at the end merging with the next block follows the symmetric rules; objects that cannot be merged are first selected as a whole.

<a id="tab-indentation"></a>

### 1.6 Tab and indentation

In a plain paragraph, Tab inserts two spaces; Shift+Tab removes up to two spaces from the start of the current line. In a list, Tab increases the level by one, but only if a preceding sibling item can serve as the parent; otherwise nothing happens and a short hint is shown. Shift+Tab decreases the level by one.

In the code editor, Tab inserts spaces up to the next indent stop (width set by "Code indent size", default 4); with multiple lines selected the whole group is indented, and Shift+Tab outdents. When the "Use Shift+Tab to auto-indent selected code" setting is on, Shift+Tab instead auto-indents the selected code. In a table, Tab moves to the cell on the right, and at the end of a row to the first cell of the next row; Shift+Tab moves symmetrically.

<a id="ime-composition"></a>

### 1.7 IME composition

Before composition starts, the selection mapping is saved and the composing state is entered. During composition the local input surface MAY update the candidate text, but replacing the view node that hosts the composition text, automatic structural conversion, and overwrites from other windows are forbidden.

Committing the composition produces one transaction and one undo unit, and the syntax refresh is processed 10 ms later. Cancelling the composition restores the pre-composition text and selection. Close, save, switch, export, and print requests MUST first make the input system end the composition, never outputting half a candidate word.

<a id="auto-pairing-smart-punctuation"></a>

### 1.8 Auto-pairing and smart punctuation

"Auto-pair brackets and quotes" is on by default: it pairs parentheses, square brackets, curly braces, and single/double quotes. "Auto-pair common Markdown syntax" (emphasis markers, backticks, etc.) is a separate setting, off by default. Auto-pairing applies only in editable text and outside composition. Full-width punctuation produced by a Chinese IME is kept exactly as typed.

Without a selection, a pair is inserted with the insertion point in the middle only when the current syntax context allows it. Typing the same character as an immediately adjacent auto-generated closer steps over that closer instead of inserting it again. Backspace inside an empty pair deletes both sides. With a selection, the pair characters wrap the selection. Code surfaces use the code editor's own bracket auto-closing rules. Paste and window sync never trigger auto-pairing.

Smart punctuation (Edit → Smart Punctuation) includes:

- Conversion timing: convert while typing (default) or convert at render time; converting while typing forces "Remap Unicode punctuation on parse" on.
- Smart quotes: off by default; paired straight quotes are converted to the user-selected double/single quote style (default “” and ‘’), which does not change automatically with locale.
- Smart dashes: off by default; by default `--` becomes an en dash and `---` an em dash; can be changed so both become em dashes.
- Remap Unicode punctuation on parse: off by default.

Code, math, link targets, and HTML markup are not converted. Conversion while typing is part of the triggering input transaction and can be reverted with a single Undo to the original characters.

<a id="inline-formatting-commands"></a>

### 1.9 Inline formatting commands

When bold, emphasis, strikethrough, code, highlight, or subscript/superscript is applied to a non-empty selection: if all selected text already has the target style, that layer is removed; otherwise the target style is applied to all selected text without changing unrelated nested styles. Cross-paragraph selections are processed per editable text leaf, never producing illegal delimiters spanning paragraphs.

A formatting command on an empty selection creates a zero-length formatting intent, and subsequent typing uses that style; running the same command again before typing cancels it. Moving the insertion point, switching blocks, opening a modal, pasting, or switching editing modes ends an unconsumed intent; an empty intent does not set dirty and does not save empty markup.

Inline code uses a run of backticks long enough not to be cut off by backticks in the content; other emphasis styles are not applied inside code. Clear Format removes only the bold, emphasis, strikethrough, code, highlight, and sub/superscript presentation within the text range, keeping links and their targets. Images, math, diagrams, and other objects that cannot be split by character always stay unchanged; deleting or converting them requires object commands, and clearing formatting across objects MUST NOT truncate the serialized text.

<a id="autocomplete"></a>

### 1.10 Autocomplete

There are two autocomplete entry points: Emoji shortcodes and code fence languages. The completion panel is a dropdown list near the insertion point, flipping above the insertion point when space is insufficient; it never covers the line containing the insertion point.

Arrow keys select, Enter/Tab confirm, Escape closes. Every result is bound to its trigger range; after the document changes, stale candidates cannot replace text at a new position.

Emoji completion ("Enable Emoji autocomplete", on by default) triggers after a colon followed by at least one letter/digit/underscore, searching by name and keyword table; confirming inserts the `:shortcode:` text, which the editor displays as the corresponding Emoji. Code language completion triggers in the fence info string and uses the language registry of [Dedicated editing surfaces and full markup-text mode](#dedicated-editing-surfaces-full-markup-text).

<a id="selection-range-deletion-commands"></a>

### 1.11 Selection and range-deletion commands

"Edit → Selection" provides: Select Paragraph/Block, Select Line/Sentence, Select Styled Scope (the same formatting range currently containing the cursor), and Select Word. "Edit → Delete Range" provides the corresponding Delete Paragraph/Block, Delete Line/Sentence, Delete Styled Scope, and Delete Word. "Edit → Jump" provides: Jump to Top, Jump to Selection, Jump to Bottom, Line Start, Line End, and extending the selection to top/bottom/line start/line end. See [Menu structure (Windows/Linux)](settings.md#menu-structure-windows-linux) for shortcuts.

<a id="selection-cursor-markup-expansion"></a>

## 2. Selection, cursor, and markup expansion

<a id="logical-selection"></a>

### 2.1 Logical selection

A selection MUST store anchor/focus, direction, surface, affinity, and document revision. Line/column positions in dedicated surfaces MUST be convertible to document scalar offsets. Whole-block selection is a distinct type and does not masquerade as an empty text range.

Mouse, keyboard, search navigation, undo, mode switching, and recovery all use the same selection adaptation rules. After re-layout, nothing depends on view objects that have been removed.

<a id="cursor-movement"></a>

### 2.2 Cursor movement

Left/Right move by grapheme cluster; crossing collapsed syntax enters the corresponding content boundary without skipping editable characters. Up/Down keep a horizontal visual goal column until horizontal movement, a text change, or a pointer action resets it.

Pressing Up on the first line of a code/math/HTML editor when already at the start of the visible line MAY move to the previous block; pressing Down on the last line when already at the end of the visible line moves to the next block. When there is no adjacent block, an empty paragraph is created only by an explicit input command; arrow keys alone never modify the document.

Home/End go to the start/end of the visual line; Primary+Home/End go to the start/end of the document. Equivalent native text navigation keys on macOS and other platforms MUST map to the same semantics.

<a id="markup-expansion-conditions"></a>

### 2.3 Markup expansion conditions

When the insertion point enters a token such as emphasis, strong, code, link, image description, or inline math, only the minimal necessary token containing the current selection boundary and its parent tokens are expanded. When a text range selection spans several tokens, the markup participating in the selection within the range is expanded, so that copy and formatting operations have a clear context.

The expansion state is updated through a cancellable 10 ms schedule; for consecutive selection changes only the last one runs. No destructive restructuring happens during composition, drag selection, or read-only mode; read-only mode MAY show information about the selected object but does not expand editable controls.

When the insertion point leaves a token it likewise collapses after 10 ms, unless a search hit, the current editing surface, or a command in progress requires it to stay expanded. Expanding and collapsing MUST NOT add undo records or dirty state.

The setting "Live rendering: show source of simple blocks (including headings) when focused" is off by default; when on, entering a simple block such as a heading shows the whole block's Markdown source.

<a id="heading-level-indicator"></a>

### 2.4 Heading level indicator

When H3–H6 receive text focus, a small `h3`–`h6` label appears in the gutter to the left of the heading, vertically aligned with the heading's first line; when the gutter is too narrow, it goes in a decoration slot at the left end of the heading's first line without covering text.

The indicator is triggered by the focus state change, with no extra wait, and appears in the next available paint. Merely hovering the mouse without moving text focus does not show the indicator. H1/H2 are distinguished by font size and show no extra level indicator.

<a id="block-toolbars-tooltips-are-not-one"></a>

### 2.5 Block toolbars and tooltips are not one mechanism

The table toolbar is triggered by a selection inside the table; the math/HTML toolbar by hover or entering editing; link preview by an explicit hover; ordinary button tooltips by an 800 ms delay. An implementation MUST NOT replace all of these with one global hover timer.

The raw-block control bar enters its shown state immediately, with a 500 ms background transition; its clickability does not wait for the background animation to finish.

<a id="drag-selection-double-click-triple-click"></a>

### 2.6 Drag selection, double-click, and triple-click

Double-click selects the word under the pointer; triple-click selects the paragraph. Decoration actions that must distinguish single from double click use a 180 ms window; selections already formed by the text system do not wait for that window. During a drag, automatic collapsing of markup in the current range stops.

When a drag selection goes past the top or bottom edge, the view auto-scrolls every frame, with speed increasing linearly with the overshoot distance, up to 800 px/s. After the drag ends, the selection mapping and expansion state are refreshed.

<a id="scroll-guarantees"></a>

### 2.7 Scroll guarantees

When restoring a selection: first record the scroll anchor, update the view, then restore the selection, and finally restore the anchor. The view scrolls on its own only for explicit navigation, search navigation, or when user typing moves the insertion point out of bounds.

Ordinary typing keeps the insertion point at least 24 px from the top and bottom edges; Typewriter mode uses the centering rule of [Display modes, zoom, and preview](interface.md#display-modes-zoom-preview). After pasting a large block of content, the view scrolls to the end of the insertion, but Undo restores the scroll position from before the paste.

<a id="undo-redo-history"></a>

## 3. Undo, redo, and history

<a id="history-boundaries"></a>

### 3.1 History boundaries

History belongs to the document session but is partitioned by editing surface: Live Preview uses the document command history, the full markup-text mode uses the text history of the current entry, and file system operations use a separate history. When the same document is open in several windows, synchronized edits are replayed through each window's own undo stack (see [Multiple windows and synchronization](workspace.md#multiple-windows-synchronization)) without creating separate content branches. One Live Preview transaction contains text, selection, and the necessary scroll restoration; visual state changes are not part of content history.

Consecutive typing may be merged only when all of these hold: same leaf block, same kind of insertion or deletion, no intervening selection movement, interval between two inputs ≤3000 ms, and total duration of the merge group ≤15000 ms. Grouping ends immediately on save, mode switch, file losing focus, structural command, paste, IME commit, or a mouse change of selection.

Each IME commit is its own unit. An automatic block conversion is attached on its own to the input transaction that triggered it, so a single Undo restores the original markup.

<a id="operation-rules"></a>

### 3.2 Operation rules

Undo applies the inverse edits in reverse order; Redo applies the forward edits in order. The logical selection and scroll associated with the same transaction are restored. Other render commits are paused during execution, and asynchronous tasks are rescheduled for the new revision afterwards.

A new content edit after Undo MUST discard the forked Redo branch. An explicit reload from disk is an undoable document replacement; if the reloaded content exceeds the history budget, the user is told that this reload cannot keep the earlier in-memory history; the draft backup still keeps the pre-reload content.

<a id="history-budget"></a>

### 3.3 History budget

The memory budget is 32 MiB; an ordinary transaction weighs 1, a whole-document replacement weighs 8, and the default maximum total weight is 160. When exceeded, trimming starts from the oldest complete transaction group; half an operation can never be trimmed.

When a single valid transaction exceeds 32 MiB, its inverse content is placed in application-managed temporary history storage, with a per-document disk budget of 256 MiB. When a safe inverse record cannot be created, the user MUST be warned before execution and allowed to cancel; Undo cannot suddenly become unavailable after the fact.

Across a normal exit, only the most recent 20 serializable transactions and the full recovery text are kept; any history that cannot be recovered does not affect text recovery.

<a id="markup-text-mode-history"></a>

### 3.4 Markup-text mode history

Each time the full markup-text mode is entered from Live Preview: commit the Live Preview content, save the pre-entry document snapshot and selection, load the full text into the text surface, and clear that surface's Undo/Redo. Pressing Undo in text mode at this point MUST NOT roll back Live Preview edits made before entering.

Text operations in this text-mode session go into this session's separate text history, and Undo/Redo run only within that history. On leaving text mode, if the content is unchanged, only the selection and view are restored; if the content changed, the complete text difference between before and after entry is registered as one "full-text modification" transaction in the Live Preview history, and the visual blocks are rebuilt. Back in Live Preview, one Undo restores the pre-entry text. Re-entering text mode again creates a new empty text history and does not carry over the fine-grained Undo of the previous text-mode session.

Local edits in code fences, math, and HTML still MUST be synchronized to document transactions, with local text undo on the active surface taking precedence; before leaving that surface they converge into an editing unit recoverable from the Live Preview history. Program initialization, window sync, and recovery MUST NOT be pushed onto a surface history as new local text. Saving does not clear history; it only ends the merge group.

<a id="file-system-undo"></a>

### 3.5 File system undo

Rename, move, copy into the workspace, and delete to the recycle bin belong to a separate file-operation history of at most 20 entries. The menu shows "Undo File Operation: <action name>"; body-text Undo can never silently change the disk.

When the user performs a permanent delete, an external program modifies the file, or the target cannot be recovered, that operation offers no fake undo. File system Undo re-validates the path and current file identity first.

<a id="dedicated-editing-surfaces-full-markup-text"></a>

## 4. Dedicated editing surfaces and full markup-text mode

<a id="surface-switching"></a>

### 4.1 Surface switching

Live Preview, full markup text, code blocks, math blocks, HTML blocks, and file preview each have their own input surface. All editing surfaces commit to the same document revision and logical position system, but Undo is partitioned per [Markup-text mode history](#markup-text-mode-history); sharing a content version does not mean sharing one fine-grained Undo stack. File preview is not a content editing surface.

The current surface MUST be committed before switching, and is hidden only after the commit succeeds. If the new surface fails to initialize, the old surface and selection are restored; it can never show a blank surface and lose edited content.

<a id="full-markup-text-mode"></a>

### 4.2 Full markup-text mode

The mode toggle shortcut is Primary+/ (View → Source Code Mode). On entry, the current normalized text is read, the selection and scroll are mapped, the Live Preview history merge group is ended, and this session's text history is created per [Markup-text mode history](#markup-text-mode-history). It shows Markdown syntax highlighting, line numbers, current-line highlight, bracket auto-closing, and search; Enter/Tab/Shift+Tab on list lines continue or indent the list. Soft wrap follows the "Auto wrap" setting (on by default), and line numbers are on. Focus mode in Source Code Mode dims text other than the current line.

> **Stack adaptation (A24):** Source Code Mode shows no Focus Mode dimming; see [system architecture · A24](../architecture.md#a24).

> **Stack adaptation (A5):** The Source Code Mode surface uses gpui-component `Input` in code-editor mode, with Markdown highlighting and structure from the tree-sitter Markdown grammar. See [System architecture](../architecture.md#a5).

Program loading and window sync generate no new user edit events. User typing goes into the current text surface history and advances the document revision; on exit, the changes are registered per [Markup-text mode history](#markup-text-mode-history) as a full-text modification transaction in Live Preview, reparsed, and the selection is mapped.

<a id="code-editing-surface"></a>

### 4.3 Code editing surface

Supports multi-line selection, Tab indentation, auto-indentation, line numbers ("Display line numbers" setting, off by default), auto wrap (on by default), language selection, and bracket closing. "Paragraph → Code Tools" and the code block context menu provide: Copy Code Content, Auto-Indent Selected Code, and Auto-Indent All Code. New fences carry no language identifier by default; an unknown language has no highlighting but remains editable.

> **Stack adaptation (A5):** The code block editing surface uses gpui-component `Input` in code-editor mode; languages with a tree-sitter grammar auto-indent with language-aware rules, and languages without one auto-indent by keeping/adjusting the previous line's indentation (recorded deviation). See [System architecture](../architecture.md#a5).

Code editors are created lazily by visibility: the initially visible region first, the rest queued and yielding between batches.

The default code language has exactly one value: None (default), Last Used Language, or a language from the registry; there is also "When to apply the default language": when typing a fence in Markdown (default), when inserting via the menu, or both. The File Settings window can override the default code language for a single file. Language values are interpreted only via the language registry; no file-specified syntax executor is loaded.

<a id="lazy-loading-unloading"></a>

### 4.4 Lazy loading and unloading

The preload range is one viewport height above and below the current viewport. Visible instances are created in the next task after ordinary scrolling stops; in busy mode creation is delayed 1000 ms during scrolling, and visible blocks are processed immediately when scrolling stops.

On document switch, node deletion, or changing a code block to another type, timers, observers, language-loading callbacks, and listeners are cancelled. A cache entry pointing to a nonexistent view is invalidated immediately.

<a id="languages-aliases"></a>

### 4.5 Languages and aliases

The language registry contains about 110 highlighting modes and about 190 selectable language names (including aliases), covering at least plain text plus JSON, JavaScript, TypeScript/TSX, HTML, XML, CSS/SCSS/Less, SQL, Python, Java, C, C++, C#, Go, Rust, Shell, PowerShell, Batch, YAML, TOML, Markdown, LaTeX, Ruby, PHP, Swift, Kotlin, Lua, R, Dockerfile, and Diff.

> **Stack adaptation (A5):** Highlighting modes come from the gpui-component highlighter (syntect + the two-face grammar set), which covers about 110 modes; PowerShell is recognized but shown without highlighting because that grammar set has no PowerShell grammar. See [System architecture](../architecture.md#a5).

Fixed aliases: js→javascript, ts→typescript, htmlmixed→html, sh/bash→shell, py→python, cpp/cc→c++, csharp/c#→c#, tex→latex, cmd/bat→batch, docker→dockerfile. Matching is case-insensitive, and the user's info string keeps its original form. Fences whose language is `sequence`, `flow`, `mermaid` (when diagrams are enabled), or `math` (when code block math is enabled) are handed to the corresponding renderer.

<a id="code-block-serialization"></a>

### 4.6 Code block serialization

The code area stores only the code text, never syntax highlighting tags. Line numbers and highlighting are derived views. When the user changes the fence language, only the info string and render category change; switching to diagram/math clears the previous preview and lint while keeping the code content.

<a id="table-editing"></a>

## 5. Table editing

<a id="creation-selection"></a>

### 5.1 Creation and selection

Ways to create: type a valid header pipe row in a paragraph and press Enter; or "Paragraph → Table → Insert Table" (Primary+T) opens a dialog, default 3 columns × 4 rows (including the header, i.e. 3 data rows), with a dialog maximum of 40 columns and 99 rows.

When there is a text selection inside a table, the table toolbar is shown above the table, from left to right: Resize Table (pops up a 6-column × 10-row quick grid plus column/row count inputs), Align Left/Center/Right (can act on a multi-column selection at once), Delete Table, and More (table menu). When space is insufficient, the toolbar goes below the table.

A single click on a cell enters text editing; dragging the edge of a row/column moves the whole row/column. Whole-table selection and cell text selection have different visual states.

<a id="row-column-operations"></a>

### 5.2 Row and column operations

The "Paragraph → Table" menu and the table context menu provide: Insert Row Above/Below (Below: Primary+Enter), Insert Column Left/Right, Move Row Up/Down (Alt+↑/↓), Move Column Left/Right (Alt+←/→), Delete Row (Primary+Shift+Backspace), Delete Column, Copy Table, Prettify Source, and Delete Table. After deleting rows/columns, the valid cell closest to the original position is kept.

The header always stays in the first row. Row/column moves and alignment settings are each one undoable transaction; afterwards the selection stays on the moved logical cell.

<a id="dragging-sizing"></a>

### 5.3 Dragging and sizing

Column widths are allocated automatically by content by default. When the number of columns makes the total width exceed the body, the table scrolls horizontally inside its block. Placeholders for dragged rows/columns can never enter copy/export.

<a id="multi-cell-paste"></a>

### 5.4 Multi-cell paste

In a table, tabular clipboard data (tab-separated text or an HTML table) is read first. Merged cells spanning rows/columns in a rich-text table are expanded into a rectangle, with the content placed in the top-left cell and the rest left empty. Keeping merged cells in the editing model is not supported.

> **Stack adaptation (A10):** HTML tables on the clipboard are read via the HTML flavor of `arboard` and parsed with html5ever. See [System architecture](../architecture.md#a10).

<a id="table-markup-text"></a>

### 5.5 Table markup text

"Prettify Source" aligns pipes by display width, counting full-width CJK characters as 2 columns; escapes in code and math keep their meaning despite alignment. Prettifying is an explicit command and does not run automatically on every keystroke.

Per-column alignment is preserved; line breaks inside the table are serialized as `<br>`, displayed as line breaks within the cell, and never create new data rows.

<a id="clipboard-drag-drop-format-conversion"></a>

## 6. Clipboard, drag and drop, and format conversion

<a id="default-copy"></a>

### 6.1 Default copy

An ordinary copy writes both rich-text HTML and plain text. The "Copy Markdown source as plain text" setting is on by default: the plain text content is the Markdown corresponding to the selection; when off, the plain text is the visible text. The rich text contains no editing markup, toolbars, selection background, internal IDs, or temporary state.

> **Stack adaptation (A10):** Plain text and images are written through the GPUI clipboard, and the HTML flavor through `arboard`. See [System architecture](../architecture.md#a10).

Explicit commands (Edit menu and context menu "Copy/Paste as…"): Copy as Plain Text, Copy as Markdown (Primary+Shift+C), Copy as HTML Code, Copy without Theme Styling, Copy Image Content, Copy as Image, Copy to MS Word, Copy as MathML, Copy as TeX, and Paste as Plain Text (Primary+Shift+V). Code blocks additionally have "Copy Code Content", and Emoji has "Copy Emoji".

> **Stack adaptation (A7):** "Copy Image Content" and "Copy as Image" rasterize the same layout used for export (tiny-skia/resvg). See [System architecture](../architecture.md#a7).

> **Stack adaptation ([A17](../architecture.md#a17)):** RaTeX does not produce MathML, so "Copy as MathML" is provided by Sumi converting the TeX source directly to MathML with `pulldown-latex`.

The "Copy/cut whole line when nothing is selected" setting is off by default.

After selecting text, the context menu offers "Search with Search Engine"; the list of search services comes from the advanced configuration `searchService` (by default one Google search entry, where `%s` is the selected text).

<a id="paste-resolution"></a>

### 6.2 Paste resolution

Precedence: explicit Paste as Plain Text → tabular data for the current table → image data/files → HTML → plain text.

Rich HTML is converted into supported Markdown structures; unsupported content is kept as HTML.

> **Stack adaptation (A10):** HTML clipboard content is read via `arboard`, parsed with html5ever, and converted to Markdown after sanitizing. See [System architecture](../architecture.md#a10).

<a id="paste-line-breaks"></a>

### 6.3 Paste and line breaks

Plain text pasted into Live Preview is interpreted as Markdown. Text pasted into a code/math/HTML input surface stays literal, without running body block parsing.

A multi-paragraph paste keeps the paragraph structure, and the selection collapses to the end of the insertion. One paste is one history unit.

<a id="file-drag-drop"></a>

### 6.4 File drag and drop

Drag-and-drop behavior is set by the Preferences option "When dropping files/folders":

| Dropped object | Default | Alternative |
|---|---|---|
| Folder | Open in the app (as the sidebar workspace) | Insert folder link |
| Markdown file | Open | Insert file link |
| Importable file (docx, rtf, tex, epub, etc.) | Import | Insert file link |

Images dropped onto the body follow the image insertion rules. Before opening, the current document's unsaved state MUST be handled first.

Dragging inside the file tree performs a file system move; only dropping into the body content area turns into inserting a link. The task is identified by the drag source and target region; the two operations can never both run.
