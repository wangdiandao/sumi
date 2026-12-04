<h1 align="center">Sumi</h1>

<p align="center">
  English | <a href="README.zh.md">中文</a>
</p>

Sumi (墨) is a high-performance, modern, and elegant cross-platform Markdown editor with live preview. You edit the rendered document directly: markup appears when the caret enters a piece of syntax and folds away when it leaves, while a full Source Code Mode edits the same document. Sumi is built with **Rust** and **GPUI** through **GPUI Kit** (`gpui-base` + `gpui-component`) and targets **Windows**, **macOS**, and **Linux**.

> **Status:** specification and architecture stage. The product specification and the locked technology stack are documented; implementation starts with `0.0.1`. See [Versioning and releases](docs/release.md) for the version-driven roadmap.

## Design goals

- **One document, edited in place.** The authoritative state is a single normalized Markdown text buffer; block trees, rendered views, outline, word count, and search hits are derived from it and bound to its revision. Unedited text round-trips byte-for-byte.
- **Native and fast.** Everything is drawn by GPUI on the GPU, including math (RaTeX), diagrams (merman), and safe HTML; no browser runtime, no WebView for editing. Typing targets P95 ≤ 16 ms input handling and a cold start to an editable document within 2 seconds.
- **Complete Markdown.** CommonMark/GFM plus tables, task lists, math, diagrams, footnotes, table of contents, callouts, front matter, and optional highlight / subscript / superscript, with interactive syntax conversion, full undo/redo, and IME support.
- **Workspace and data safety.** File tree, file list, outline, find and replace, Quick Open, workspace search, autosave, always-on draft backups, external-change reloads, and same-document sync across windows.
- **Export and themes.** Built-in PDF, HTML, and image export, Pandoc-based formats, printing, five built-in themes with JSON user overrides, Focus and Typewriter modes, and spell checking.
- **Open and private.** Apache-2.0 licensed with no trial, license activation, usage telemetry, or crash uploading; network access is limited to update checks against GitHub Releases, on-demand dictionary downloads, and remote resources the document itself references.

## Technology stack

| Layer | Choice |
| --- | --- |
| Language | Rust (edition 2024, toolchain locked in `rust-toolchain.toml`) |
| UI framework | GPUI via `gpui-kit` (pins the matching `gpui-pre` snapshot) |
| Controls | `gpui-component`; custom surfaces on `gpui-base` |
| Markdown | `pulldown-cmark` with Sumi's incremental dialect layer |
| Math / diagrams | RaTeX / merman |
| Export | `parley` + `krilla` (PDF), `resvg` / `tiny-skia` (images), Pandoc (optional) |
| Spell checking | `spellbook` (Hunspell-compatible) |

See [System architecture](docs/architecture.md#tech-stack) for the full locked stack and the design adaptations.

## Project documentation

- [Documentation index](docs/index.md)
- [Product specification](docs/index.md#product-spec)
- [System architecture](docs/architecture.md)
- [Development guide](docs/development.md)
- [Versioning and releases](docs/release.md)
- [Contributing](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md)

## License

Sumi is licensed under the [Apache License 2.0](LICENSE).
