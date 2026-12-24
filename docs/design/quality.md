# Timing, security, resources, and quality targets

English | [中文](quality.zh.md)

> This document is part of the Sumi product specification. See the [documentation index](../index.md#product-spec) for the specification overview and reading order, and [System architecture](../architecture.md#design-adaptations) for the implementation stack and design adaptations.

<a id="complete-event-timing-animation-contract"></a>

## 1. Complete event timing and animation contract

<a id="time-semantics"></a>

### 1.1 Time semantics

In the timing tables, a delay is a task scheduling parameter, a duration is the length of a presentation animation, and a deadline is the limit by which work MUST terminate or enter an error. Actual visible frames MAY be quantized by the display refresh period; a frame callback MUST NOT be interpreted as a fixed 16 ms.

Every task MUST have an owner, a trigger event, a guard, a re-entrancy policy, a cancel action, and a completion signal. Document switches, node deletion, component closing, and permission changes MUST cancel the corresponding tasks. Clearing only the timer without preventing old asynchronous results from being committed does not count as completed cancellation.

<a id="editing-dedicated-rendering"></a>

### 1.2 Editing and dedicated rendering

| Task | Time | Merge/cancel rule | Visible effect |
|---|---:|---|---|
| Initial auxiliary refresh | 80 ms after the base view | Canceled by a new epoch | Scheduling of word count, outline, and visible dedicated resources |
| Markup expand/collapse | 10 ms | Trailing; latest selection wins | Delimiters and focus decorations |
| Syntax refresh after IME commit | 10 ms | After this composition transaction completes | Local parse of the current block |
| Structure check on focus leave | 50 ms | Recomputed if the target revision changes | Necessary conversion of the old block |
| Single/double-click decoration decision | 180 ms | Multi-click cancels the single-click decoration | Does not delay native text selection |
| Normal syntax queue | 200 ms | Rescheduled after each batch finishes | Dirty block updates |
| Busy syntax queue | 500 ms | Same as above | Lower frequency of non-essential decorations |
| Scroll adjustment on input | Normal 20 / busy 200 ms | Trailing | Insertion point stays visible |
| Window sync increment | Immediate | Sent by the focused window | Other windows replay the edits |
| Full-text sync compensation | 500 ms | Trailing debounce | Full-text sync guarantees consistency |
| Code caret blink | One visibility toggle per 530 ms | Focused only; shown again after input | Full cycle 1060 ms |
| Rich-text caret | Controlled by the system accessible caret policy | Respects the system "stop blinking" setting | Does not force the same frequency on its own |
| Math editing preview | 100 ms | Trailing + revision check | Preview of the current formula |
| Diagram editing preview | 200 ms | Trailing + revision check | SVG / equivalent vector result |
| Spell check | 200 ms after an edit; first check with the initial auxiliary refresh | Trailing + revision check; a new edit cancels the running check | Underlines of misspelled words |
| Diagram theme/zoom update | 500 ms | Merges the latest configuration | Does not modify the code |
| HTML preview | 100 ms | Trailing; forced commit on exit | Safe preview |
| iframe height | Next available frame | Merged per frame | Changes block height and keeps the scroll anchor |
| iframe initial compensation | 300/1000/3000/5000 ms | Canceled when the frame/epoch becomes invalid | Bounded height measurement |
| Layout read/write batch | Next available frame; 16 ms fallback without such a mechanism | Once per frame | Measure first, then mutate |

> **Stack adaptation ([A6](../architecture.md#a6)):** iframes are presented as placeholder cards with "Open externally"; the placeholder height is determined during layout, so the "iframe height" and "iframe initial compensation" rows apply only when embedded content is actually rendered; placeholder cards still MUST follow "changes block height and keeps the scroll anchor". "Next available frame" means GPUI's next frame (`on_next_frame` / repaint).

<a id="controls-search-file-operations"></a>

### 1.3 Controls, search, and file operations

| Task | Time | Condition |
|---|---:|---|
| Generic button tooltip show | 800 ms wait + 150 ms fade-in | Hover on the same control, no click/typing occurred |
| Generic tooltip quick reuse | Wait skipped within 2000 ms after the last leave | Same interface session; a new modal does not inherit it |
| Generic tooltip hide | 150 ms fade-out, visibility removed after 100 ms | Does not host interactive controls |
| Floating toolbar tooltip | 1500 ms wait | No menu open, target not suppressed |
| Toolbar tooltip cooldown | 600 ms | Switching buttons within the cooldown shows immediately |
| Footnote preview leave | 500 ms | Neither the reference nor the preview is hovered |
| Document search | Normal 50 / busy 100 ms | Trailing; does not run during IME |
| Search after IME ends | 100 ms | Latest query |
| Search slice resume | 50 ms | Each slice runs no more than 8 ms |
| Settings search | 100 ms | Trailing |
| Settings locate highlight | 4000 ms | A new locate resets it |
| File list loading indicator | 500 ms | Shown only if still not finished |
| File row temporary highlight | 2000 ms | A new highlight cancels the old state |
| File tree drag-over expand/collapse | 1000/3000 ms | Same valid target; subsequent switches 5000 ms |
| Polling watcher interval | 500 ms | Only on Linux or when the system watcher fails |
| Drop insertion scheduling | 20 ms | Target selection is saved first |
| Normal notification | 10000 ms | Paused on hover/focus/blur; errors do not auto-hide |
| Auto save and draft backup | Outer 1000 ms + idle callback, at most 10000 ms | Auto save only for documents with a path; within one task save first, then back up |
| Periodic save/backup | 600000 ms | Every 10 minutes |
| Zoom action | Wheel leading-only 500 ms | Only when "Zoom with Ctrl+mouse wheel" is on; menu commits are not throttled |
| Zoom indicator | 3000 ms | A new action resets it |

<a id="animation-parameters"></a>

### 1.4 Animation parameters

The default animation easing has `ease-out` semantics. Animations affect presentation only; they do not delay keyboard focus or command execution and do not change hit areas.

Layout changes with transition animations: sidebar show/hide and width commit; title area / body / status bar boundaries moving with the sidebar; File Menu Panel navigation and content fade-in; context menu fade-in; find bar expansion and appearance of the replace row and message row; notification banner appearance/disappearance; file list reordering; editor toolbar button collapsing and position movement; typewriter-mode scrolling (user scrolling can interrupt it). Specific durations are determined by the base styles and are not acceptance items; loading indicators and upload progress animations run only while visible and stop immediately on completion or cancellation.

> **Stack adaptation ([A1](../architecture.md#a1)):** "Base styles" means Sumi's base theme tokens and gpui-component's motion settings, no longer CSS transitions.

<a id="timing-acceptance"></a>

### 1.5 Timing acceptance

On a foreground, idle reference machine, a scheduled timer MUST NOT actually fire earlier than its specified delay; the allowed error is one display frame plus 10 ms. Under heavy load the actual delay is reported, but the cancellation and latest-version-wins rules MUST NOT be broken.

The heading focus indicator has no extra delay and should appear on the next available frame after the focus state is committed.

<a id="errors-security-privacy-resource-boundaries"></a>

## 2. Errors, security, privacy, and resource boundaries

<a id="error-classification"></a>

### 2.1 Error classification

| Category | Behavior | Protection rule |
|---|---|---|
| Incomplete Markdown | Keep literal text and continue editing | No blocking error dialog |
| Local math/diagram error | Line/column diagnostics, stale result, or source text | Never delete the source input text |
| Rendering dependency failure | Local retry, text fallback | Core editing remains available |
| Save failure | Save-failure banner above the body, Retry / Save As | Unsaved marker not cleared; draft backup kept |
| Export failure | State the reason and converter output | Do not overwrite the old target; do not change the document |
| External modification | Silently reload when there is no unsaved content; otherwise ask whether to reload | Reload is undoable |
| Model inconsistency | Stop new mutations, protect the text, recover | Never auto-save a corrupted structure |
| File too large | Enter "file too large" mode and suggest Source Code Mode | Never truncate content and pretend success |

<a id="permission-boundaries"></a>

### 2.2 Permission boundaries

Document content, images, diagrams, HTML, and imported files are all treated as data. They cannot grant new file permissions, launch programs, modify configuration, or send credentials. Host APIs MUST validate the caller, paths, and parameters.

External commands (upload command, after-export command, custom export, Pandoc) may only come from the user's explicit configuration in Preferences; parsing document content by itself MUST NOT trigger them. Previewing, opening Markdown, and recovering drafts MUST NOT automatically run user-defined programs.

Arbitrary code execution, arbitrary file reads/writes, and arbitrary window control are not exposed to embedded content. Links are opened only through explicit user actions.

<a id="file-access"></a>

### 2.3 File access

The application reads and writes local files with the current user's permissions; the sidebar workspace, document directories, and image paths are accessed as ordinary file paths. `.textpack` extraction rejects path traversal and absolute-path members.

<a id="network-privacy"></a>

### 2.4 Network and privacy

Networking behaviors and their switches:

| Behavior | Default | Notes |
|---|---|---|
| Automatic update check | On | Can be turned off; checks the project's GitHub Releases; optional pre-release channel (off by default) |
| Remote images, iframes, and other remote resources in documents | Loaded directly | Requested as soon as the document opens |
| Spell-check dictionary download | On demand | Downloaded from a public Hunspell dictionary repository when a language is selected |
| Upload tool download, image upload | After user configuration | Through third-party tools |

> **Stack adaptation ([A6](../architecture.md#a6), [A8](../architecture.md#a8), [A13](../architecture.md#a13)):** iframes and audio/video are presented as placeholder cards, so their remote content is not requested when the document opens; it is handed to the system browser/player only when the user runs "Open externally". Remote images are still loaded directly. Dictionary downloads are performed by the `spellbook` dictionary manager; update checks and downloads are performed by the Sumi updater.

The crash-report component in the editor process does not send by default. Logs do not record body text, credentials, or the clipboard.

> **Stack adaptation ([A14](../architecture.md#a14)):** Sumi does not bundle a crash-report uploader; it only records crash logs locally, and no crash information is sent automatically.

<a id="external-processes"></a>

### 2.5 External processes

Upload commands and the after-export "Run command" are executed as shell command lines, with escaped image paths appended; on Windows the console code page is first switched to UTF-8. Pandoc is invoked with arguments. A process exit does not mean the target is valid; the output MUST be checked and error output shown to the user.

<a id="resource-budgets"></a>

### 2.6 Resource budgets

| Object | Limit and handling |
|---|---|
| Live Preview file size | Above about 2 MB enters "file too large" mode |
| File list | First batch 600 files / 4000 entries; files above about 1 MB are not included |
| Workspace search | 2 MB per file, about 20 hits per file |
| Single formula input | About 10 KiB |
| Upload command output buffer | 2 MiB |

Degrading beyond a threshold MUST show the reason and allow the user to keep the text.

<a id="crashes-restart"></a>

### 2.7 Crashes and restart

After an abnormal exit, unsaved content can be recovered from draft backups ([Draft recovery](workspace.md#draft-recovery)). Restarting does not automatically retry uploads or custom commands.

<a id="accessibility-internationalization-quality-targets"></a>

## 3. Accessibility, internationalization, and quality targets

<a id="keyboard-assistive-technology"></a>

### 3.1 Keyboard and assistive technology

All core functions MUST be reachable by keyboard alone. Menus support arrow keys, Home/End, first-letter navigation, Enter to execute, and Escape to exit level by level; dialogs have a focus loop and restore the original focus.

The editing area exposes multi-line text and the semantics of the current mode; special blocks have a name, a type, and exit instructions. Formulas provide math semantics or equivalent spoken text, diagrams provide a summary, and images use alt. Errors are announced through a status channel that does not interrupt input; severe save failures have higher priority.

> **Stack adaptation ([A3](../architecture.md#a3)):** Assistive-technology semantics are exposed through GPUI Kit's AccessKit integration; the equivalent spoken text of a formula is generated from its TeX source (RaTeX does not produce MathML).

<a id="contrast-focus"></a>

### 3.2 Contrast and focus

Application control text should meet readable contrast; no information may be expressed only by low-contrast decoration, and selection, error, and active states also carry a shape or text cue. Keyboard focus MUST have visible feedback, and mouse hover is never the only usable entry. The application provides no separate high-contrast display setting; a dark appearance is achieved through dark themes.

<a id="internationalization"></a>

### 3.3 Internationalization

The interface language follows the system by default; about 35 interface languages are provided (including Simplified Chinese, Traditional Chinese, English, Japanese, and others), and a change takes effect after restart; all user-facing text uses localized resources, and custom shortcuts are keyed by English menu text ([Custom shortcuts](settings.md#custom-shortcuts)). File names and body text support full Unicode.

The body supports basic bidirectional text layout; the interface provides no RTL layout.

<a id="system-preferences"></a>

### 3.4 System preferences

The window follows the system dark/light mode (together with the dark theme option in [Themes and user styles](settings.md#themes-user-styles)). The application provides no separate reduce-motion setting.

<a id="performance-acceptance-environment"></a>

### 3.5 Performance acceptance environment

Reference environment: 4 available CPU cores, 16 GiB memory, SSD, 1920×1080/60 Hz display, 100% system scaling, no other CPU/IO pressure. Use a release build, fixed built-in fonts and theme, and offline local documents. Every platform is measured separately; results from one platform never substitute for another.

| Metric | Release gate |
|---|---|
| Empty document ready for input | Cold start ≤ 2 s, warm start ≤ 1 s |
| 100 KiB ordinary document editable | ≤ 800 ms |
| 1 MiB document basic text visible | ≤ 2 s; dedicated resources follow their own deadlines |
| Ordinary typing input handling | P95 ≤ 16 ms, P99 ≤ 50 ms |
| Ordinary typing to visible text | P95 ≤ 50 ms |
| Find in a 100 KiB document | First results ≤ 200 ms, complete ≤ 1 s |
| Save 1 MiB of text | Local SSD P95 ≤ 500 ms, excluding user dialogs |
| Window layout responsiveness | Common operations do not show consecutive main-interaction-thread blocking > 100 ms |
| Steady-state memory | A single 1 MiB ordinary document ≤ 512 MiB, excluding the explicit large-image budget |
| Long-session leaks | After repeatedly opening and closing 100 documents, retained memory growth ≤ 10% of baseline or 32 MiB, whichever is larger |

> **Stack note:** The "main interaction thread" in this table and in [Priority and concurrency](rendering.md#priority-concurrency) is GPUI's foreground thread; all gate values are unchanged.

These are product acceptance metrics, not unconditional promises for arbitrary hardware, networks, or diagram complexity. When tests miss a target, the implementation MUST be optimized or the supported scope explicitly reduced; the documented gates MUST NOT be silently relaxed.
