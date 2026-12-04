# Documentation index

English | [中文](index.zh.md)

<a id="product-spec"></a>

## Product specification

The product specification defines the behavior, defaults, timing, layout, data formats, and error handling Sumi must exhibit, independent of implementation technology; the implementation stack and the few adaptations are described in [System architecture](architecture.md). Each document has its own numbering and they reference each other through semantic anchors. Recommended reading order:

| Document | Contents |
| --- | --- |
| [Product scope, startup, and release criteria](design/product.md) | Specification authority and terms, product positioning and scope, measurement conventions, first-launch defaults and setting precedence, frozen decisions and release gates, deployment and launch arguments, welcome / updates / help |
| [Interface layout, visuals, and display modes](design/interface.md) | Main window regions and window styles, sidebar / status bar / floating outline, visual system and the five built-in themes, overlay layering and responsive breakpoints, menus / dialogs / notifications / find bar / Quick Open, focus / typewriter / zoom / read-only modes, component layout and state contract |
| [Document model, Markdown dialect, and file formats](design/document.md) | Authoritative state and core records, document invariants and transaction contract, Markdown dialect and parsing precedence, parsing, serialization, and text fidelity, file-level metadata, TextBundle / TextPack containers, math and diagram capabilities, import/export dialects, settings storage and migration |
| [Input, selection, history, and editing surfaces](design/editing.md) | Input routing and Enter / Backspace / Tab / IME rules, interactive syntax conversion and auto-pairing, selection and markup expansion, undo grouping and history budget, dedicated editing surfaces and Source Code Mode, table editing, clipboard and drag-and-drop |
| [Rendering pipeline, math, diagrams, HTML, and images](design/rendering.md) | Rendering stages and incremental flow, unified scheduling and derived invalidation, async task identity / caching / cancellation, math, diagrams, safe HTML preview and embeds, image insertion / paths / upload |
| [Outline, search, workspace files, saving and recovery, and multiple windows](design/workspace.md) | Outline, table of contents, footnotes, and word count, find/replace and the regex contract, Quick Open and workspace search, file library and file operations, save / autosave / draft recovery / external modification, multi-window sync and host capabilities |
| [Export, printing, and format capabilities](design/export.md) | Export profiles and flow, per-format fields, HTML construction, PDF pagination and headers/footers, image export, Pandoc conversion, printing and write safety |
| [Settings, themes, spelling, commands, and shortcuts](design/settings.md) | Preferences window and per-group fields, File Settings window, themes and user styles, spell checking and dictionaries, command registration, menu structure, shortcuts and customization, context menus |
| [Timing, security, resources, and quality targets](design/quality.md) | Event timing and animation parameters, error classes, permission boundaries and external processes, network and privacy, resource budgets, accessibility and internationalization, performance acceptance environment and gates |
| [Acceptance matrix and deterministic vectors](design/acceptance.md) | The complete acceptance matrix numbered by domain (D / E / R / B / F / X / U) and character-exact input–operation–result vectors (V / T / G) |

<a id="architecture-and-development"></a>

## Architecture, development, and releases

- [System architecture](architecture.md): the locked stack (Rust + GPUI Kit / `gpui-component`), process and threading model, Cargo Workspace dependency graph, UI feature slices, core subsystems, the design adaptation list (A1–A20), and the key decision record.
- [Development](development.md): branch conventions, workspace organization, coding conventions, testing tiers and acceptance mapping, development environment, and local checks.
- [Versioning and releases](release.md): version rules, the version-driven roadmap, changelog rules, installer packaging, and the release workflow.
- [Contributing](../CONTRIBUTING.md): issues and pull requests, scope and specification compliance, review, and upstream collaboration.
