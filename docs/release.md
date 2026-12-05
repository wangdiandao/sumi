# Versioning and releases

English | [中文](release.zh.md)

<a id="version-policy"></a>

## Version policy

Every crate in the workspace uses the semantic version in the root manifest's `[workspace.package]`. Sumi does not plan work in abstract phases; every milestone is defined by an actual version number:

1. **`0.0.x` — milestones before the first public release (`0.0.1`–`0.0.6`)**
   - Each completed milestone increments `patch`.
   - Internal interfaces, settings structures, and file contracts may evolve freely; no official installers are published to end users.
2. **`0.1.0` — first public release**
   - Passes the [release gates](design/product.md#release-gates) on Windows, macOS, and Linux and locks the forward-compatibility promise for settings storage and migration, file-level metadata, and container formats.
3. **`0.y.z` (`0.1.0 <= v < 1.0.0`) — public iteration**
   - Increment `minor` (`y`, resetting `z`): a new feature milestone, a specification version change, or a breaking change to settings storage / file contracts.
   - Increment `patch` (`z`): backward-compatible bug fixes, platform fixes, dependency security updates, and small UX refinements.
   - A release mixing several kinds of change takes the highest applicable level; every breaking change MUST document migration steps in [CHANGELOG.md](../CHANGELOG.md).
4. **`1.0.0+` — stable (strictly [SemVer 2.0.0](https://semver.org/))**
   - `major`: incompatible changes to settings storage, file-level metadata, or other public contracts.
   - `minor`: backward-compatible features and public deprecations.
   - `patch`: backward-compatible bug fixes and security patches.

Changes to the specification itself (defaults, visible behavior, timing, layout, formats) follow [Design closure and release decision](design/product.md#design-closure-release-decision): update the specification documents first, then ship them with a version; never change them implicitly in code.

<a id="versioned-roadmap"></a>

## Version-driven roadmap

| Target version | Milestone | Scope | Acceptance |
| --- | --- | --- | --- |
| **`0.0.1`** | Project skeleton and headless document core | Cargo workspace, `rust-toolchain.toml`, CI, and dependency-direction guard; `sumi-text` (encodings, line endings, graphemes), `sumi-syntax` (dialect parsing, incremental reparsing, faithful serialization), `sumi-document` (document records, transactions, undo history, basic block editing commands), and `sumi-config` defaults | The document and syntax matrix (D series), ordinary input and structure vectors, and file byte and compatibility vectors pass headlessly |
| **`0.0.2`** | Live Preview editing and application shell | `sumi-editor` Live Preview (block views, inline decorations, markup expansion, selection, IME) and Source Code Mode; the `sumi-app` window shell (Classic / Unibody styles, menu bar, status bar, single instance), New / Open / Save / Save As, recent files; `sumi-theme` with the Clean and Midnight themes; `zh-CN` / `en-US` UI | Markdown can be created, opened, edited, and saved on all three platforms; the editing, selection, and history matrix (E series) and on-device system IME checks pass |
| **`0.0.3`** | Workspace and data safety | Sidebar file tree / file list / outline, document find and replace, Quick Open, workspace full-text search, file operations and watching, autosave, draft backup and recovery, external modification, same-document multi-window sync, TextBundle / TextPack | The search, files, and recovery matrix (F series) and fault-injection tests pass |
| **`0.0.4`** | Rich content | Table editing, code blocks (highlighting, auto-indent), math (RaTeX + numbering / references / macros), diagrams (merman, `flow`, `sequence`), the safe HTML subset and embed placeholders, image insert / copy / move / upload, clipboard and drag-and-drop, footnotes / table of contents / callouts | The rendering and async race matrix (R series), the tables, derived content, and resources matrix (B series), and the math and diagram vectors pass |
| **`0.0.5`** | Export, settings, and theme completeness | HTML / PDF / image export and printing, Pandoc import and export, custom commands; the five built-in themes and user overrides; complete Preferences and File Settings windows, custom shortcuts, spell checking, focus / typewriter / read-only / zoom, non-Markdown file preview | The export and print matrix (X series) and export vectors pass |
| **`0.0.6`** | Release readiness | Welcome page, update checks (GitHub Releases), bundled help documents, installers and file associations on all three platforms, accessibility, the UI languages required by the specification, performance tuning to the gates | The interface, timing, security, and accessibility matrix (U series), timing and interface layout vectors, and performance gates pass |
| **`0.1.0`** | **First public release** | All release gates completed on Windows, macOS, and Linux; forward-compatibility promise for settings storage and file contracts locked | Every [release gate](design/product.md#release-gates) is met |

<a id="changelog"></a>

## Changelog

User-facing changes are recorded under `Unreleased` in [CHANGELOG.md](../CHANGELOG.md) when a PR merges: new features, noticeable fixes, security and performance improvements, platform requirement changes, and settings / file-format migration notes. Pure documentation, repository process, CI-only adjustments, and internal refactors without external impact are not recorded. Entries are grouped by area: `Editing`, `Rendering`, `Files & Workspace`, `Export`, `UI & Themes`, `Platform & Packaging`, `Breaking & Migration`.

When preparing a release:

1. Reconcile `Unreleased` against every commit since the previous release tag.
2. Move the changes under a `## X.Y.Z - YYYY-MM-DD` heading and keep an empty `## Unreleased` section at the top.
3. Use that version section as the GitHub Release body (the in-app update dialog shows the same notes) and append a `Full Changelog` comparison link.

<a id="installer-packaging"></a>

## Installer packaging

| Platform | Format | Artifact name | Notes |
| --- | --- | --- | --- |
| Windows | NSIS 3.x installer | `Sumi-<version>-windows-<arch>-setup.exe` | The install directory contains the uninstaller and `resources`; optional Markdown file association and `PATH` entry; `/S` silent install for in-app updates; uninstall keeps user documents and the user data directory |
| macOS | `.app` bundle in a DMG | `Sumi-<version>-macos-<arch>.dmg` | Declares Markdown document types; launch with `open -a Sumi file.md` |
| Linux | AppImage and `.deb` | `Sumi-<version>-linux-<arch>.AppImage` / `sumi_<version>_<arch>.deb` | Desktop file and MIME associations; invoke the executable name directly from the command line |

- Every release ships matching `.sha256` files and `SHA256SUMS.txt`; the in-app updater discovers artifacts by the names above and verifies SHA-256 before installing ([A13](architecture.md#a13)).
- Installers include text editing, the five built-in themes and their fonts, offline code highlighting / math / diagram capability, the English spell-check dictionary, and help documents; Pandoc is not bundled.
- Code signing and notarization are settled in the `0.1.0` release process.

<a id="packaging-layout"></a>

### Packaging inputs and pipeline

- **Architecture labels**: `<arch>` is `x64` / `arm64` for Windows and macOS, `x86_64` / `aarch64` for the AppImage, and `amd64` / `arm64` for the `.deb` (the Debian architecture); `<version>` is `[workspace.package].version`. In the `.deb` control file a SemVer pre-release is written with `~` (`0.2.0~beta.1`) so that it sorts before the release; the file name keeps the SemVer version.
- **Inputs**: the NSIS script, the macOS `Info.plist`, and the Linux desktop entry, icon, `AppRun`, and `.deb` control template live in `packaging/{windows,macos,linux}/`. The themes, fonts, English dictionary, and help documents are compiled into the executable, so the installers ship one executable plus license notices (Sumi, bundled fonts, dictionaries): under `resources\licenses` on Windows, `Contents/Resources/licenses` on macOS, and `/usr/share/doc/sumi` on Linux.
- **Local build**: `cargo run -p xtask -- dist [--target <triple>] [--out <dir>]` builds the release executable and the host platform's installers, then writes a `.sha256` per artifact and `SHA256SUMS.txt` for every artifact in the output directory (default `target/dist`). It needs `makensis` (NSIS 3.x, or the `MAKENSIS` variable) on Windows, `hdiutil` on macOS, and `appimagetool` (or `APPIMAGETOOL`), `dpkg-deb`, and `dpkg-shlibdeps` on Linux.
- **Windows installer**: installs per user without elevation into `%LOCALAPPDATA%\Programs\Sumi` (changeable on the directory page) and remembers the directory, so the in-app updater's `/S` run upgrades the same installation and keeps the earlier component choices. The optional "Associate Markdown files" component registers `md`, `markdown`, `mmd`, `mkd`, `mdwn`, `mdown`, `mdx`, `mdtxt`, `mdtext`, `rmd`, `rmarkdown`, and `qmd` under `HKCU\Software\Classes` (it lists Sumi in "Open with" and becomes the default only for extensions without a user handler; generic text extensions are not claimed); "Add to PATH" edits the user `PATH`. The uninstaller removes only what the installer wrote.
- **macOS bundle**: `Sumi.app` (executable `sumi`) declares `net.daringfireball.markdown` (imported type with the extensions above), TextBundle / TextPack, and plain text as editable document types; until signing is settled the bundle carries an ad-hoc signature.
- **Linux packages**: the desktop entry declares `text/markdown` and `text/x-markdown`; the `.deb` installs `/usr/bin/sumi`, and its dependencies come from `dpkg-shlibdeps` plus the libraries GPUI loads at run time.
- **Release pipeline**: `.github/workflows/release.yml` builds `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, `x86_64-apple-darwin`, and `x86_64-unknown-linux-gnu` with the same `xtask dist`, checks that the tag equals `v<version>`, aggregates `SHA256SUMS.txt`, and on a `vX.Y.Z` tag creates the GitHub Release with the `CHANGELOG.md` section of that version as its notes. A manual run (`workflow_dispatch`) only uploads the artifacts to the workflow run and never publishes.

<a id="prepare-and-publish"></a>

## Prepare and publish

1. **Release PR**: update `[workspace.package].version` and internal dependency versions, refresh `Cargo.lock`, curate `CHANGELOG.md`, and sync version notes in the documentation.
2. **CI and on-device checks**: confirm all CI checks on `main` pass on all three platforms (formatting, Clippy, Rustdoc, headless tests, specification vectors, `gpui_kit::test` UI tests), and complete the on-device checks and performance measurements the release gates require, recording results in the release PR.
3. **Tag and distribute**: create an annotated `vX.Y.Z` tag on `main`; the release pipeline builds installers and checksum files for all three platforms and attaches them to the GitHub Release.
