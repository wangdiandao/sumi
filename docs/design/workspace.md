# Outline, search, workspace files, saving and recovery, and multiple windows

English | [中文](workspace.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [system architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="outline-table-contents-references-statistics"></a>

## 1. Outline, table of contents, references, and statistics

<a id="heading-index-anchors"></a>

### 1.1 Heading index and anchors

Each heading records its node ID, level, visible text, markup text range, and export anchor. The anchor algorithm is fixed: Unicode NFC → strip inline decorations but keep visible content → lowercase Latin letters → remove anything other than letters/digits/spaces/hyphens/underscores → turn runs of spaces into `-` → merge consecutive `-` → trim `-` at both ends; an empty result becomes `section`.

Duplicate anchors get suffixes `-1`, `-2`, and so on in document order. In-document link resolution first matches the exact anchor, then the URL-decoded anchor; it MUST NOT jump to a wrong section by fuzzy heading matching.

<a id="outline-view"></a>

### 1.2 Outline view

The outline appears on the sidebar's "Outline" page (Primary+Shift+1). Its context menu offers: Highlight Current Heading, Filter, Expand All/Collapse All, Collapsible Outline/Flat Outline. The setting "File → Outline: Use collapsible outline in left panel" is off by default (that is, all levels are shown flat by default). Level jumps do not create fictitious headings; an item is attached only to its nearest ancestor of a smaller level. Clicking an entry scrolls the body to the corresponding heading.

When "Highlight Current Heading" is on, the heading nearest the top of the viewport is highlighted; highlighting does not change the body selection. Filtering uses case-insensitive substring matching and keeps matches together with their ancestor paths. When the outline is empty, "Outline is empty" is shown.

<a id="document-table-contents"></a>

### 1.3 In-document table of contents

A `[TOC]` block shows all H1–H6 headings; as a derived block its entries MUST NOT be edited directly one by one; clicking an entry jumps to the corresponding heading. Link styling follows the theme.

The TOC and outline refresh after headings change. Multiple TOC blocks share the same heading index.

<a id="footnote-preview"></a>

### 1.4 Footnote preview

Hovering over a footnote reference shows a floating preview of the footnote content, scrolling when overlong; it closes on leaving. Clicking the reference jumps to the definition; the definition provides an entry back to the reference location. Changing a footnote definition updates all reference previews and the export content at the same time.

<a id="word-character-statistics"></a>

### 1.5 Word and character statistics

Statistics are shown at the right of the status bar; clicking cycles between words, characters, lines, and reading time. "View → Toggle Word Count Popover" opens the statistics popover, a two-column table: whole document and current selection, each with words, characters, lines, and reading time.

- Words: each CJK character counts as 1; a run of Latin letters/digits counts as 1 word. The YAML front matter is metadata and adds no words.
- Characters: counted by the length of the Markdown source text.
- Lines: number of line breaks in the source text + 1.
- Reading time: words ÷ reading speed, rounded; under 1 minute shows "≤ 1 min". Reading speed is set in "Appearance → Word Count", default 382 words/minute (presets 120/240/382, customizable 1–999).

Statistics updates are scheduled together with input; save and export do not wait for statistics tasks.

<a id="find-replace-quick-open"></a>

## 2. Find, replace, and Quick Open

<a id="document-find"></a>

### 2.1 Document find

The find bar (Primary+F) appears at the top of the content viewport; replace (Primary+H) adds a replace input row below it. Literal text, case sensitivity, whole word, and regular expression are supported, all off by default; the match count is shown. Enter/F3 goes to the next match, Shift+Enter/Shift+F3 to the previous one, and Escape closes the bar and restores the original selection.

In Live Preview the search scope is the visible semantic text, also including the editing text of code/math/HTML; the same content MUST NOT be matched twice in both the preview and the text surface. Full markup text mode searches the complete markup text, and the UI shows the current scope.

<a id="search-execution"></a>

### 2.2 Search execution

Ordinary input uses a 50 ms trailing debounce, 100 ms in busy mode; after IME composition ends, the search starts 100 ms later. Each query generates a requestId, and stale results and their subsequent chunks MUST be discarded.

Each search chunk runs for at most 8 ms and then continues after a 50 ms delay; the first screen of results is returned first. A single regular-expression query has a total compute budget of 500 ms and MUST be forcibly terminable; malicious or complex expressions MUST NOT be allowed to hang the editing thread. A timeout shows an explicit error and does not fall back to unexplained literal matching.

At most 10000 document matches are displayed; beyond that "10000+" is shown, and before Replace All a bounded complete match MUST still be finished or explicitly refused; it MUST NOT replace only the displayed portion.

<a id="regular-expression-contract"></a>

### 2.3 Regular-expression contract

Unicode-aware character classes, groups, named groups, quantifiers, alternation, lookahead/lookbehind, and replacement captures are supported. Each zero-length match advances by at least one Unicode scalar, and at most one match is reported at the end of the document, to avoid infinite loops.

Replacement strings support `$0` for the whole match, `$1`–`$99` for numbered groups, `${name}` for named groups, `$$` for a literal dollar sign, and `\n`/`\t`/`\\`. A missing capture group is treated as an empty string; an invalid named group shows an error and does not modify the document.

Whole-word boundaries are determined by Unicode letters/digits/connector characters; continuous CJK text is not automatically segmented into words, so users need plain matching or a regular expression.

> **Stack adaptation ([A11](../architecture.md#a11)):** The regular-expression engine for document find is `fancy-regex` (supporting lookaround, named groups, and Unicode classes); the 500 ms budget and forced termination of [Search execution](#search-execution) run off the editing thread and rely on the engine's backtracking limit to stay terminable.

<a id="replace"></a>

### 2.4 Replace

Replacing the current match modifies only that range and then moves to the next match. Replace All first computes all edits against a frozen revision and then applies them in reverse order as one transaction. If the document revision changes, matching is redone and the user MUST confirm again; old offsets MUST NOT be applied to new text.

In Live Preview the non-editable derived TOC is not a direct replacement target; when a match falls in code/math/HTML, its real text is replaced, triggering invalidation of the dedicated rendering.

<a id="quick-open"></a>

### 2.5 Quick Open

The shortcut Primary+P opens it (File → Quick Open). The panel is a floating input box horizontally centered in the window, its top close to the upper edge of the content viewport, with a result list below; each row shows the file name and relative path. Toggling the sidebar does not change its position.

Recent files are listed initially. The query matches only file names, case-insensitively; it is split on whitespace and word order MUST be kept (any text may appear between words), with `*` acting as a separator; at most 100 items are shown. Enter opens, Escape closes; it closes on losing focus.

<a id="workspace-content-search"></a>

### 2.6 Workspace content search

The sidebar search page (Primary+Shift+F) runs a search when Enter is pressed after typing; it does not scan the whole disk on each keystroke. Case sensitivity, whole word, and regular expressions are supported. It is executed by the built-in ripgrep: files starting with a dot are skipped, the per-file limit is 2 MB, and at most about 20 matches are returned per file; file-name matches supplement the results. Results list matching lines grouped by file.

> **Stack adaptation ([A11](../architecture.md#a11)):** Instead of bundling an rg executable, ripgrep's library crates are used in-process (`ignore` for traversal, `grep-searcher` for searching) with a matcher implemented on `fancy-regex`, so workspace search and document find follow the same [Regular-expression contract](#regular-expression-contract) regular-expression contract; skipping dot files, the 2 MB limit, and about 20 matches per file stay unchanged.

Clicking a result opens the file and locates the text range.

<a id="file-library-workspace-file-system-operations"></a>

## 3. File library, workspace, and file-system operations

<a id="file-types"></a>

### 3.1 File types

Extensions edited as Markdown: md, markdown, mmd, mkd, mdwn, mdown, mdx, mdtxt, mdtext, rmd, rmarkdown, qmd, apib, txt, text, and files without an extension. The default extension for new files is determined by the Preferences option "Default file type": .md (default), .markdown, .text, or custom.

A file larger than about 2 MB enters "File too large" mode, which warns about performance risk and suggests using Source Code Mode.

Executable syntax in MDX is only displayed as text/HTML and never executed.

<a id="workspace-filtering"></a>

### 3.2 Workspace and filtering

A window can be associated with one workspace root (Open Folder). The file tree and file list hide entries starting with a dot by default and exclude directories such as `node_modules`; "Show hidden files/folders" is off by default.

File tree display modes: "Supported files (Markdown and plain text)" (default), "Custom", "All files"; file list (articles view) modes: "Supported files" (default), "Custom". Custom mode is defined by a list of glob rules, with a `!` prefix meaning exclusion.

<a id="file-list-scanning"></a>

### 3.3 File list scanning

The first scan at startup covers at most 600 files or 4000 entries, whichever is reached first; the remainder continues in the background. The file list does not include files larger than about 1 MB. The advanced configuration `maxFetchCountOnFileList` (default 500) limits the number of files whose summaries the file list reads at once.

<a id="sorting-recent-records"></a>

### 3.4 Sorting and recent records

The folder menu at the bottom of the sidebar offers sorting: by folder, natural, by name, by modified date, by created date, with ascending/descending switchable.

"Record recently used files and folders" is on by default; the "Clear recently used files and folders" button clears the records. The File menu's "Open Recent" lists the records and also provides "Reopen Closed File" (Primary+Shift+T) and "Clear Items".

Recent records are two separate lists, recent files and recent folders, each ordered most recently used first, holding at most 50 files and 20 folders; when a list is full the oldest entry is dropped. A file is recorded after it is successfully opened by any entry point (Open, Open Recent, Quick Open, the sidebar, launch arguments, dragging in) or after Save As / the first save of an untitled document writes it to a new path; a folder is recorded after it successfully becomes the workspace root. Untitled documents and failed opens are never recorded. Recording an entry that already exists moves it to the top instead of duplicating it. Path identity uses the absolute, lexically normalized path (`.` and `..` resolved, no trailing separator, symbolic links not resolved); on Windows and macOS it is compared case-insensitively, on Linux case-sensitively, and the most recently recorded spelling is the one displayed.

When recording is off, no new entries are added but existing ones are kept until cleared; "Clear Items" and the Preferences "Clear" button empty both lists. Before a list is presented, entries whose target no longer exists are removed; opening an entry whose target has gone shows the open failure and removes that entry. The lists are stored in `recent.json` in the user data directory; an unreadable or invalid file yields empty lists without failing startup, and invalid entries are skipped individually. Recent records are independent of [Startup restoration](product.md#startup-restoration): the last closed files and folder are kept in session state and are not affected by clearing or turning off recent records. The host layer may present the recent files list in platform entry points such as the Windows jump list.

<a id="file-watching"></a>

### 3.5 File watching

Windows/macOS use the system's recursive directory watching; on Linux, or when system watching fails, polling is used instead (depth 4, 500 ms interval, symbolic links not followed). After an event is received, the affected paths are re-stat'ed; events caused by saves from the same application MUST be de-duplicated. External changes are handled per [Saving, autosave, recovery, and external conflicts](#saving-autosave-recovery-external-conflicts).

<a id="create-rename-copy-move-delete"></a>

### 3.6 Create, rename, copy, move, and delete

File tree context menu: Open, Open in New Window, Undo Last File Operation, New File, New Folder, Search, Articles (list view)/File Tree (tree view) toggle, Rename, Duplicate, Delete, Properties, Copy File Path, Open File Location, Expand All/Collapse All. The File menu additionally has: Move To…, Save As, Delete…, Properties…, Open File Location…, Reveal in Sidebar.

A new file is named "Untitled" by default, with an incrementing number for name clashes. Names follow the target platform's legal characters; errors are shown inside the input box.

Deletion goes to the system recycle bin by default; there is also "Delete Permanently" with a separate confirmation.

<a id="tree-drag-behavior"></a>

### 3.7 Tree drag behavior

Dragging within the file tree moves files/folders. Hovering a drag over a collapsed directory for a while expands it automatically. Dragging onto itself or one of its own subdirectories does nothing.

<a id="import"></a>

### 3.8 Import

"File → Import" supports: Word (docx), RTF, TeX/LaTeX, reStructuredText, org-mode, Wiki (MediaWiki/DokuWiki), Epub, Textile, and OPML, all performed through the external converter Pandoc (≥2.0); when Pandoc is not installed, the user is prompted to install it. Import does not overwrite the input file: if the current document is a blank untitled document the import goes into it, otherwise the import result opens in a new window. Dragging in an importable file performs an import by default.

<a id="portable-document-containers"></a>

### 3.9 Portable document containers

The directory-style `.textbundle` and the ZIP-style `.textpack` are supported (whether they are enabled is controlled by an internal option, on by default; see [First launch and default settings](product.md#first-launch-default-settings)); both are treated as one document rather than an ordinary folder; details are in [Directory and archive containers](document.md#directory-archive-containers).

The file tree shows a container as a single document and does not display its internal attachments. Once opened, the document path is the container itself and the body is the text member inside the container; relative attachments are resolved against the container root. A `.textpack` is extracted to a temporary directory when opened and repacked and written back when saved.

When a `.textbundle` is saved, `assets` attachments no longer referenced by the body are removed automatically (backed up before deletion).

<a id="saving-autosave-recovery-external-conflicts"></a>

## 4. Saving, autosave, recovery, and external conflicts

<a id="document-persistent-state"></a>

### 4.1 Document persistent state

Each document records: path, encoding, line-ending style, final-newline attribute, unsaved marker, the file modification time and content at the last read/write, and draft backup state.

"Unsaved" is defined as the current content differing from the last successfully written content. Undoing back to exactly the same content after edits clears the unsaved marker; theme, zoom, selection, and scrolling do not produce an unsaved state. The window title shows the unsaved marker after the file name (see [Window style and title area](interface.md#window-style-title-area)).

<a id="explicit-save-flow"></a>

### 4.2 Explicit save flow

1. Finish composition input and commit the current dedicated surface.
2. If there is no path, show the save dialog first; cancelling keeps the document untitled and unsaved.
3. Generate the complete content according to the file's encoding, line-ending, and final-newline settings.
4. Serialize writes to the same path (write lock) to avoid concurrent writes within the same application.
5. Write a temporary backup copy in the target's directory (named with a `.~` prefix).
6. Overwrite the target file and flush it to disk, then read it back and compare the content for consistency.
7. On success delete the temporary copy, update the "last successfully written content" and modification time, and clear the unsaved marker; if new edits arrived during the save, it stays unsaved.
8. On failure keep the temporary copy and the unsaved state, and show the save-failure banner above the body offering Retry/Save As.

<a id="autosave"></a>

### 4.3 Autosave

Preferences "File → Auto Save" is off by default. When on, documents that already have a path are saved after content changes following the schedule of [Draft backup scheduling](#draft-backup-scheduling) (1000 ms outer delay + idle callback, at most 10000 ms); there is also a timed save and backup every 10 minutes. Autosave never shows a path picker and never performs the first save of an untitled document.

"Save automatically without asking when switching files in the sidebar" is off by default; when autosave is on, this option is forced on and cannot be changed.

<a id="close-quit"></a>

### 4.4 Close and quit

When the same document is still open in another window, closing the current window does not ask to save. When the last window closes: with no unsaved content it closes directly; with unsaved content it asks "Save / Don't Save / Cancel"; a never-edited blank untitled document closes directly. "Don't Save" does not overwrite the file on disk, but the draft backup is kept and can be retrieved via "Recover Unsaved Drafts".

On Windows/Linux, closing the last window quits the application. On quit, unsaved state is handled window by window; if the user cancels in any one of them, the entire quit is aborted.

<a id="external-modification"></a>

### 4.5 External modification

When watching detects that the current file was modified by an external program (determined by comparing modification time and content):

- The current document has no unsaved content: reload silently, restoring the nearest mappable selection and scroll; this reload can be reverted with "Edit → Undo".
- The current document has unsaved content: show the confirmation "The file content has been modified by an external program. Reload from disk? You can revert this afterwards with Edit → Undo", and the user chooses to reload or keep the current content.

"File → Reload from Disk" performs the same reload manually at any time. When the file is deleted externally, the current document is not cleared; on save it is recreated at the original path or saved elsewhere.

<a id="draft-backup-scheduling"></a>

### 4.6 Draft backup scheduling

Draft backup is always on and has no switch. After each content change a backup task is scheduled 1000 ms later and runs during idle time, starting at most 10000 ms after the first change; when autosave is on, the same task first saves the file and then backs it up. There is also a timed task every 600000 ms (10 minutes).

The backup hands the document path (or untitled identifier), encoding, whether there is unsaved content, scroll position, line-ending style, final-newline attribute, and the complete content to the host layer, which writes it into the drafts/backup area of the application user-data directory. While composition input is not yet committed, only the last committed text is protected.

> **Stack adaptation ([A21](../architecture.md#a21)):** The "main process" of the original design becomes an in-process host layer: backup requests are submitted across the logical host-capability boundary of [Logical host capabilities](#logical-host-capabilities), with the same validation and error contract.

<a id="draft-recovery"></a>

### 4.7 Draft recovery

The "Recover Unsaved Drafts" button in Preferences "File → Save & Recover" opens the drafts directory in the system file manager; drafts are named `date-filename.md`, and the user opens the desired version themselves. The macOS version additionally offers "Browse All Versions/Revert To" (system version history).

> **Stack adaptation ([A18](../architecture.md#a18)):** GPUI does not provide system document version history; macOS "Browse All Versions/Revert To" are connected to system file versions (NSFileVersion via `objc2-foundation`) in the `sumi-host` platform layer; the requirement is unchanged.

When the application starts again after an abnormal exit, unsaved content can be recovered from the backups saved per [Draft backup scheduling](#draft-backup-scheduling); the recovered result opens as an unsaved document and does not automatically overwrite the original path.

<a id="multiple-windows-synchronization"></a>

## 5. Multiple windows and synchronization

<a id="window-model"></a>

### 5.1 Window model

Each window has one active document. Opening a file already open in some window switches to that window; the user can choose "Open in New Window" in the file tree so that the same document appears in multiple windows. "View → Switch Between Open Documents" (Primary+Tab) cycles between windows.

<a id="same-document-synchronization"></a>

### 5.2 Same-document synchronization

When the same document is open in multiple windows, the currently focused window is the edit source: its edits are sent incrementally to the other windows, which replay these edits through their own undo stacks. In addition, a full-text sync with a 500 ms debounce acts as compensation to guarantee eventual content consistency.

Synchronized edits do not trigger duplicate disk saves; each window keeps its own selection and scroll.

<a id="incremental-messages"></a>

### 5.3 Incremental messages

A sync message should carry the document identity, source window, and edit content. When the receiver finds it cannot apply an increment, the full-text sync result prevails.

<a id="sync-cadence"></a>

### 5.4 Sync cadence

Ordinary text changes send increments immediately; full-text sync compensates with a 500 ms debounce.

<a id="logical-host-capabilities"></a>

### 5.5 Logical host capabilities

Between the application's editing core and operating-system capabilities there is a constrained message or call boundary; physically it may be in-process or multi-process, but authorization and data validation MUST NOT be omitted.

In Sumi all windows run in one process: the multi-window sync of [Same-document synchronization](#same-document-synchronization) through [Sync cadence](#sync-cadence) passes between GPUI windows over typed channels, and the host-capability boundary of this section is implemented as a typed Rust API boundary with the same authorization, validation, and the request/response/error contract of [Errors and subscriptions](#errors-subscriptions).

| Capability | Input | Output |
|---|---|---|
| Open document | User-authorized path or dialog request | bytes, fileInfo, diskBaseline |
| Save document | Document identity, target, and content | Write result, modification time, or error |
| Watch | Authorized root and filter rules | Path changes with event sequence numbers |
| Read attachment | Document/workspace authorization context and resource reference | Data/media info or rejection |
| Settings read/write | scope, schema version, key/value | Effective settings, diagnostics |
| Export | Frozen document snapshot, profile, target | jobId and status events |
| Cancel task | jobId, requestId | accepted/finished status |
| Window operation | Current window identity and enumerated action | Success or platform rejection |
| Open externally | Validated URL/file and proof of user action | Success or error |

<a id="errors-subscriptions"></a>

### 5.6 Errors and subscriptions

Every response has requestId, success, and data or error; error contains a stable code, a localizable messageKey, retryable, and necessary details. Underlying exception objects MUST NOT be exposed directly to document content.

Subscriptions return an unregisterable handle, and closing a window MUST release all its subscriptions. Unknown message types, malformed fields, and invalid senders are always rejected; there is no "best effort" fallback.
