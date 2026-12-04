# Contributing to Sumi

English | [中文](CONTRIBUTING.zh.md)

## Issues and pull requests

- Search existing issues and PRs before opening a new one. Bug reports should include a minimal reproduction (a sample document and the exact key or mouse sequence), the operating system and version, display scaling, the input method if relevant, and expected vs. observed behavior. When a behavior is covered by an acceptance ID or vector in the [acceptance specification](docs/design/acceptance.md), cite it.
- Feature proposals should describe the concrete writing or editing use case and point to where it fits in the [product specification](docs/index.md#product-spec). Behavior outside the specification needs a specification change first.
- Branch from the latest `main` using `<type>/<short-topic>` (for example `feat/live-preview-enter`, `fix/crlf-roundtrip`, `docs/rendering-spec`). Keep each PR focused on a single problem and link the corresponding issue. See [branch naming conventions](docs/development.md#contribution-workflow-and-branch-naming).

## Scope and specification compliance

- The [product specification](docs/index.md#product-spec) is the acceptance basis: its MUST / MUST NOT / MAY rules, defaults, timing, layout, and data contracts cannot be relaxed or "improved" silently in code. To change behavior, update the bilingual specification documents in the same PR and explain the user-visible impact.
- Respect the [system architecture boundaries](docs/architecture.md):
  - Never add GPUI or UI dependencies to crates other than `sumi-editor` and `sumi-app`.
  - Bring in the GPUI stack only through `gpui-kit`; build controls with `gpui-component`.
  - Keep `sumi-app` organized as feature slices (`shell` + `features/*`); every feature has a single business entry point and every text change goes through a transaction.
- Where the stack cannot reproduce a specified mechanism, propose an entry in the [design adaptations](docs/architecture.md#design-adaptations) table instead of diverging in code.
- Sumi does not accept trial, license activation, usage telemetry, crash uploading, or other features that send data to project-operated servers.

## PR review and merge

- Follow the [coding conventions](docs/development.md#coding-conventions) and [testing conventions](docs/development.md#testing-conventions). Contributors are responsible for reviewing and verifying all submitted code, including AI-assisted work.
- When a change affects settings storage, file-level metadata, container formats, or other compatibility contracts, document the compatibility impact and migration path in [the changelog](CHANGELOG.md).
- Record reproducible verification commands, target platforms, and results in the PR description, including the acceptance IDs or vectors covered. Include screenshots or recordings for visual changes, and note on-device checks for IME, native dialogs, or printing.
- Record user-visible changes under `Unreleased` in [CHANGELOG.md](CHANGELOG.md). Pure documentation changes are excluded; see [changelog rules](docs/release.md#changelog).
- PRs merge after maintainer approval, resolution of review comments, and green required CI checks on the latest commit.

## Upstream issues and contributions

Report issues directly to the upstream project when behavior belongs outside Sumi:

- Styled controls, theming, menus, title bars, and the code editor component belong in GPUI Kit's [`gpui-component`](https://github.com/longbridge/gpui-kit); focus, keyboard navigation, text input hosting, IME, and accessibility infrastructure belong in `gpui-base`.
- Windowing, GPU rendering, text shaping, and platform events belong in Zed's GPUI.
- TeX layout belongs in RaTeX; Mermaid parsing and layout belong in merman; PDF writing belongs in `krilla`; Hunspell-compatible checking belongs in `spellbook`; CommonMark/GFM tokenization belongs in `pulldown-cmark`.

When an upstream bug affects Sumi, link the upstream issue or PR from a local tracking issue and document any temporary workaround along with its removal condition. See [upstream contributions](docs/development.md#upstream-contributions).
