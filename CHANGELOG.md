# Changelog

See [versioning and releases](docs/release.md) for the version policy, the version-driven roadmap, and the release process.

## Unreleased

### Added

- Live Preview editing: Markdown markup collapses outside the caret and expands when the selection touches it; headings, emphasis, code, links, lists, task lists, quotes, callouts, code blocks, tables and horizontal rules render in place.
- Source Code Mode with line numbers and Markdown highlighting, toggled from View or the status bar, keeping the caret position.
- Keyboard and mouse editing: grapheme, word, line and document movement, word/block selection by double/triple click, clipboard, undo/redo and IME composition.
- Application shell: drawn Classic menu bar (File, Edit, Paragraph, Format, View, Themes), status bar with word count, and window titles with an unsaved marker.
- New, Open, Save and Save As, with an unsaved-changes prompt on close and an Open Recent list.
- Single instance: launching Sumi again forwards the files to the running instance.
- Clean and Midnight themes, remembered across launches.
- Simplified Chinese and English UI, following the system language by default.
- Draft backups of unsaved work, optional autosave (Preferences, off by default), and recovery of unsaved documents after an abnormal exit; "Don't Save" keeps the draft.
- Files changed by other programs reload automatically when there is nothing unsaved, or after confirmation; File > Reload from Disk. Both can be undone.
- Sidebar with the workspace file tree and the document outline (View > Toggle Sidebar, Outline, File Tree); File > Open Folder, and folders passed on the command line open as the workspace.
- Quick Open (Primary+P): find files of the workspace and recent files by name.
- Workspace search (Primary+Shift+F): search the Markdown files of the open folder, with match case, whole word and regular expressions; results are grouped by file and open at the match.
- File tree context menu: Open, Open in New Window, New File, New Folder, Rename (inline), Duplicate, Delete to the recycle bin, Undo Last File Operation, Properties, Copy File Path, Open File Location, Expand All and Collapse All.
- Open and save TextBundle and TextPack documents: the container opens as one document, attachments that the text no longer references are backed up and removed on save, and Save As can create either container.
- Articles view (Primary+Shift+2): the workspace files as a flat list with excerpts and modified times; toggle and New File in the sidebar bottom bar.
- Paper, Folio and Journal themes.
- The same file can be open in several windows (Open in New Window); edits appear in the other windows and a save in one leaves the others saved. View > Switch Between Open Documents (Primary+Tab).
- Live Preview renders derived content: math (block and inline, numbering and tags, with diagnostics on errors), `mermaid` / `flow` / `sequence` diagrams (Preferences "Markdown → Diagrams"), syntax-highlighted code blocks, raw HTML in the safe subset (iframe/video/audio as cards with "Open Externally"), and local and remote images. Rendering runs in the background; a rendered block shows its source above the preview while the caret is inside it.
- Non-Markdown text and code files (such as `.js`, `.json`, `.rs`) open in a read-only code view with syntax highlighting and line numbers; other files open in their system application.
- Preferences window (File > Preferences, Primary+,) with the Files, Editor, Image, Markdown, Appearance and General groups, search, changes saved at once and applied live where possible; File Settings window (File > Properties) that writes title, author, code language, line ending, image paths and PDF/HTML fields into the file's front matter.
- View modes: Focus Mode (F8) dims all but the current block, Typewriter Mode (F9) keeps the current line centered, Read-Only Mode locks the document; whole-window zoom (Primary+Shift+= / - / 0, optional Ctrl+wheel) is remembered; saving a file that is read-only on disk offers Save As.
- File > Export: PDF, HTML, HTML without styles and image export with math, diagrams and highlighted code, Pandoc formats and custom commands, with progress and Cancel, Export with Previous Settings (Primary+Shift+E) and Export and Overwrite with Previous Settings; File > Print (Alt+Shift+P) hands the paged PDF to the system PDF viewer; File > Import converts Word, RTF, LaTeX, reStructuredText, Org, wiki, Epub, Textile and OPML through Pandoc, with a download link when Pandoc is not installed.
- Welcome page on the first launch to choose the interface language; Help > Welcome reopens it.
- Update checks against the project's GitHub Releases: automatic shortly after launch and daily (on by default, optionally including pre-releases), and Help > Check for Updates. The update window shows the release notes with Download, Skip This Version and Remind Me Later; on Windows the installer is downloaded, its SHA-256 verified, installed silently and Sumi restarts.
- Help menu: bundled Quick Start, Markdown Reference, Install and Use Pandoc, Custom Themes, Use Images, Data Recovery and Version Control, Credits and Change Log documents; Project Website, Source Repository, Feedback and About.
- File menu: Reopen Closed File (Primary+Shift+T), Move To, Save All, Open File Location, Reveal in Sidebar, and Delete to the recycle bin or permanently (with its own confirmation). Open documents follow files that are moved or renamed, also when that is undone.
- Word count: click the status bar figure to cycle through words, characters, lines and reading time; View > Toggle Word Count Popover shows them for the document and the selection. YAML front matter no longer adds words.
- Editor toolbar (View > Toolbar, off by default) floating below the text, moving buttons into More in narrow windows.
- Optional separate theme for dark mode, following the system's light/dark setting while Sumi runs.
- Buttons to turn off Focus Mode and Typewriter Mode, and an optional collapsible outline with Expand All / Collapse All.
- On launch, Sumi can restore the last closed folder, the last closed files and folder, or open a chosen folder. The file tree and file library preferences apply at once.
- Files and folders dropped into the window open, import or insert a link, per file kind as set in Preferences.
- Preferences > Export and File > Export > Export Settings: add, remove, rename and reorder export profiles, and edit their options, after-export actions and the global export options.
- View > Developer Tools (Shift+F12) opens the interface inspector in debug builds when debugging is enabled.
- Paragraph > Table: Insert Table with a size dialog (Primary+T), insert, move and delete rows and columns, Copy Table, Format Table Source and Delete Table.
- Paragraph > Code Tools: Copy Code Content and Auto Indent for the selected or all code of a code block.
- Edit: Copy as Plain Text, Markdown (Primary+Shift+C) or HTML Code, Copy without Theme Styling, Copy Image Content, Paste as Plain Text (Primary+Shift+V), Jump To, Refresh All Math Expressions, line endings and Insert Final Newline on Save.
- Format: Inline Math, Comment, Hyperlink (Primary+K, selects the target inside a link) and Insert Image (Primary+Shift+I).
- Emoji autocomplete: type a colon and a few letters, then choose with the arrow keys and Enter or Tab (Preferences > Editor, on by default).
- Context menu in the editing area with the commands for the clicked text, table, code block, link or image.
- Spell checking in Live Preview and Source Code Mode: misspelled words in body text are underlined, and the context menu offers suggestions, Learn, Ignore and Unlearn Spelling. The language is detected automatically or chosen in the panel opened by Edit > Spell Check or the status bar; US and UK English are built in, other dictionaries are downloaded and verified when selected.

### Platform & Packaging

- Installers for all three platforms: a per-user Windows setup (`Sumi-<version>-windows-<arch>-setup.exe`) with optional Markdown file association and PATH entry and silent `/S` install for updates, a macOS DMG whose `Sumi.app` opens Markdown documents, and a Linux AppImage and `.deb` with a desktop entry and `text/markdown` association; every release lists SHA-256 checksums (`.sha256` and `SHA256SUMS.txt`).
- macOS: files opened from Finder or with `open -a Sumi` open in Sumi, also while it is running.
