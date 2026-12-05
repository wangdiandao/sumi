# Development

English | [中文](development.zh.md)

<a id="contribution-workflow-and-branch-naming"></a>

## Contribution workflow and branch naming

- See [Contributing](../CONTRIBUTING.md) for issue proposals, scope compliance, and review requirements.
- Branch from the latest `main` using lowercase English and hyphens, `<type>/<short-topic>` (for example `feat/live-preview-enter`, `fix/crlf-roundtrip`, `docs/rendering-spec`), and link the corresponding issue in the PR description.
- Choose the prefix by purpose: `feat/`, `fix/`, `docs/`, `test/`, `refactor/`, `perf/`, `ci/`, `chore/`, `release/`.

<a id="workspace-and-module-organization"></a>

## Workspace and module organization

Sumi enforces a one-way dependency graph through a multi-crate workspace. See [System architecture](architecture.md#workspace-module-layout) for the full graph and crate responsibilities:

- **Headless core (`crates/sumi-{text,syntax,document,config,theme,render,persist,workspace,host,export,spell,net}`)**: the document model, dialect parsing and serialization, editing command semantics, derived rendering, persistence, workspace, settings, themes, export, spelling, and online services, with zero GPUI dependencies. Platform implementations of `sumi-host` are isolated in `src/platform/{windows,macos,linux}/`.
- **Editing surfaces (`crates/sumi-editor`)**: Live Preview and Source Code Mode surfaces built on GPUI Kit. They only route input and present results; editing semantics call into `sumi-document`.
- **Desktop application (`crates/sumi-app`)**: `shell/` + `features/*` vertical feature slices, the command registry, the multi-window sync hub, and localization resources.
- **Repository automation (`xtask`) and packaging (`packaging/`)**: `cargo run -p xtask -- deps` guards the dependency direction; `cargo run -p xtask -- dist` builds the installers from the inputs in `packaging/` (see [Installer packaging](release.md#packaging-layout)).
- The root `Cargo.toml` declares `[workspace.package]`, `[workspace.dependencies]`, and `[workspace.lints]`. The GPUI stack enters only through the single `gpui-kit` dependency (see [Locked technology stack](architecture.md#tech-stack)). An automated test guards the dependency direction: any crate other than `sumi-editor` / `sumi-app` that pulls in GPUI fails it.

<a id="coding-conventions"></a>

## Coding conventions

- **Specification first**: locate the current specification from the [documentation index](index.md). Changes to product behavior, defaults, timing, layout, data contracts, architecture, or the stack update the bilingual documents (`*.md` and `*.zh.md`) in the same PR before the implementation changes. The specification's MUST / MUST NOT / MAY cannot be relaxed by an implementation.
- **Register design adaptations**: a specification mechanism the stack cannot reproduce as written may only be handled through an `A#` entry in the [design adaptations](architecture.md#design-adaptations) table, marked in the corresponding specification section; never change observable behavior implicitly in code.
- **Respect module boundaries**:
  - Crates other than `sumi-editor` and `sumi-app` stay free of GPUI and fully testable headlessly.
  - Each feature has exactly one business entry point; menus, shortcuts, toolbars, file events, and automatic tasks only dispatch commands.
  - Every text change goes through a transaction; view refreshes never rewrite text behind the model's back.
  - Each feature slice owns its GPUI `Entity`, input state, and scroll handles; the root view does not accumulate cross-feature fields or a global modal enum.
- **Text positions**: logical positions are always Unicode scalar value offsets; caret movement and deletion follow extended grapheme clusters. Conversions to and from GPUI / rope UTF-8 byte offsets must be explicit and never mixed.
- **Asynchronous tasks**: tasks carry document identity, epoch, revision, and a cancellation token, and re-validate identity on completion; cancellation is idempotent and temporary resources are released within 1 second of reaching a terminal state.
- **Data safety**: all file writes go through a same-directory temporary file → `sync_all` → atomic replace; unencodable characters, truncation, and write failures must surface as errors, never as false success.
- **UI controls**: prefer `gpui-component` components and theme tokens; when custom drawing is necessary, build on `gpui-base` behavior and accessibility infrastructure and never hard-code colors or font sizes.
- **Localization**: every user-visible string comes from `rust-i18n` resources, with `zh-CN` and `en-US` maintained together; no UI text is hard-coded.
- **Logging and privacy**: logs never record document text, credentials, or clipboard contents; external commands come only from user configuration.
- **Rust conventions**: Rust 2024; narrow visibility (`pub(crate)` / `pub(super)`); library boundaries define domain errors with `thiserror`, carrying stable error codes and localization message keys; no `unwrap` / `expect` in library code (tests excepted); prefer static dispatch and closed enums.

<a id="testing-conventions"></a>

## Testing conventions

Choose the lowest effective tier for the behavior under test:

| Tier | Mechanism and location | Coverage |
| --- | --- | --- |
| Pure unit tests | Plain `#[test]` inside each crate | Text offsets and graphemes, encoding detection and transcoding, dialect parsing and faithful serialization, settings normalization and migration, theme merging, cache keys and task state machines |
| Specification vector tests | Data-driven tests such as `crates/sumi-document/tests/vectors/`, with the vector ID in the test name (for example `v01_…`, `t03_…`) | Text, selection, undo, file-byte, math, diagram, and export vectors from the [deterministic vectors](design/acceptance.md#deterministic-input-operation-result-vectors); timing vectors use a controlled clock |
| Acceptance matrix mapping | Acceptance IDs (`D01`, `E07`, `R10` …) in test names or comments | Every ID in the [complete acceptance matrix](design/acceptance.md#complete-acceptance-matrix) maps to at least one automated test or a documented on-device check; bug fixes keep a regression case |
| Headless UI integration tests | `#[gpui_kit::test]` and `gpui_kit::test` (enable `gpui-kit/test-support`) | Editing surfaces, markup expansion, overlay layering, focus cycling, menus and shortcuts, responsive breakpoints, layout vectors |
| Fault injection tests | Injected write failures, disk changes, process interruption, and out-of-order window sync | Save, autosave, draft backup and recovery, external modification, multi-window sync (required by the release gates) |
| Performance benchmarks | Release builds with fixed documents and themes, `cargo bench` / dedicated timing tools | Every metric in the [performance acceptance environment](design/quality.md#performance-acceptance-environment), recorded per platform |
| On-device verification | Manual, or a real window driven by `agent-desktop` | System IMEs, native file dialogs, printing, font rasterization, file association and single-instance forwarding, real on-screen latency |

Test-writing conventions:

- Use plain `#[test]` when no GPUI `App` / `Window` is needed.
- Verify scheduling periods, debouncing, timeouts, and cancellation with a deterministic executor and a controlled clock; never assert timing with real `sleep`.
- Each assertion covers the applicable text, node model, selection, history, dirty state, visible result, and persistence side effects; a similar screenshot or "the file exists" is not success.
- Record verification results (platform, version, document, operation sequence, and outcome) in the corresponding issue or PR; do not commit process logs or screenshots.

<a id="upstream-contributions"></a>

## Upstream contributions

- When GPUI Kit (`gpui-base`, `gpui-component`), GPUI (Zed), RaTeX, merman, `krilla`, `spellbook`, `pulldown-cmark`, or another upstream has a defect, first build a minimal reproduction against the currently locked version.
- Follow the upstream repository's contribution, testing, and licensing rules, and submit a minimal, verifiable patch focused on a single problem.
- Link the upstream issue / PR from a local tracking issue and record any temporary workaround with its removal condition; do not replace upstream fixes with long-lived forks or `[patch]` entries.

<a id="development-environment"></a>

## Development environment

Install [Rustup](https://rustup.rs/). The toolchain is locked by `rust-toolchain.toml` at the repository root (Rust `1.100.0` with `clippy` and `rustfmt`).

| Platform | Status | Build dependencies |
| --- | --- | --- |
| Windows 11 x64 | Target platform | Visual Studio Build Tools ("Desktop development with C++" workload, including MSVC x64 and the Windows SDK) |
| macOS (Apple Silicon / x64) | Target platform | Xcode Command Line Tools |
| Linux (Ubuntu 24.04 x64) | Target platform | A standard C/Rust toolchain plus the Vulkan, Wayland / X11, xkbcommon, and fontconfig development packages GPUI needs |

- Pandoc-format cases in export tests need Pandoc ≥ 2.0 installed locally; without it those cases are skipped and the result says so.
- When working in parallel Git worktrees, point `CARGO_TARGET_DIR` at the main checkout's `target` directory to reuse incremental build caches.

<a id="local-checks"></a>

## Local checks

The Cargo workspace is created in `0.0.1`. Before committing or updating a PR, run the checks that match the change:

```powershell
git diff --check origin/main
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
$env:RUSTDOCFLAGS = '-D warnings'; cargo doc --locked --workspace --no-deps --all-features
cargo test --locked --workspace --all-features
```

Targeted tests while iterating on the headless core:

```powershell
cargo test --locked -p sumi-text -p sumi-syntax -p sumi-document
```
