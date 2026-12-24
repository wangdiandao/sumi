//! The editor entity: owns the document session, routes input to
//! `sumi-document` commands, paints the caret and selection, hosts the
//! platform input handler (IME, A16) and switches between Live Preview and
//! Source Code Mode (`docs/design/editing.md`).

mod spelling;

pub use spelling::{SPELL_DELAY, SourceMenu, SpellTarget};

use crate::completion::Completion;
use crate::derived::{
    DerivedStats, DerivedStore, Presentation, RenderEnv, RenderSettings, code_digest,
};
use crate::display::{Typewriter, dim_code, line_range};
use crate::model::{Composition, Derived, LeafKind, ModelOptions, VBlock, ViewModel};
use crate::preview::{BlockBounds, EditorLabels, PreviewTheme, decode_image};
use crate::projection::InlineObject;
use crate::render::{DerivedCx, MarkColors, Rendered, render_model_with};
use crate::search::{SearchCorpus, SearchScope};
use gpui_kit::base::text::TextViewStyle;
use gpui_kit::base::text::editor_host::{
    BlockNode, CodeBlock, FlowPosition, LeafGeometry, RenderContext, collect_leaf_geometry,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sumi_document::{
    Command, Document, EditRequest, Origin, Outcome, Selection, TextEdit, execute, minimal_diff,
};
use sumi_render::diagram::DiagramOptions;
use sumi_render::math::MathRenderOptions;

/// Key context of the editing surface.
pub const CONTEXT: &str = "SumiEditor";
/// Key context while the completion list is open.
const COMPLETION_CONTEXT: &str = "SumiEditor completion";
const COMPLETION_BINDING: &str = "SumiEditor && completion";

actions!(
    sumi_editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        MoveWordLeft,
        MoveWordRight,
        SelectWordLeft,
        SelectWordRight,
        MoveLineStart,
        MoveLineEnd,
        SelectLineStart,
        SelectLineEnd,
        MoveDocStart,
        MoveDocEnd,
        SelectDocStart,
        SelectDocEnd,
        Newline,
        SoftNewline,
        PrimaryNewline,
        Backspace,
        Delete,
        Indent,
        Outdent,
        SelectAll,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
        CloseCompletion,
    ]
);

/// Key bindings of the editing surface itself (navigation and editing keys).
/// Menu shortcuts (undo, clipboard, formatting, …) are bound by the
/// application command registry to the same actions.
#[must_use]
pub fn bindings() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mac = cfg!(target_os = "macos");
    let (word, line_mod, doc_up, doc_down) = if mac {
        ("alt", "cmd", "cmd-up", "cmd-down")
    } else {
        ("ctrl", "", "ctrl-home", "ctrl-end")
    };
    let mut v = vec![
        KeyBinding::new("left", MoveLeft, c),
        KeyBinding::new("right", MoveRight, c),
        KeyBinding::new("up", MoveUp, c),
        KeyBinding::new("down", MoveDown, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("home", MoveLineStart, c),
        KeyBinding::new("end", MoveLineEnd, c),
        KeyBinding::new("shift-home", SelectLineStart, c),
        KeyBinding::new("shift-end", SelectLineEnd, c),
        KeyBinding::new(doc_up, MoveDocStart, c),
        KeyBinding::new(doc_down, MoveDocEnd, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("shift-enter", SoftNewline, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("escape", CloseCompletion, Some(COMPLETION_BINDING)),
    ];
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    v.push(KeyBinding::new(
        leak(format!("{word}-left")),
        MoveWordLeft,
        c,
    ));
    v.push(KeyBinding::new(
        leak(format!("{word}-right")),
        MoveWordRight,
        c,
    ));
    v.push(KeyBinding::new(
        leak(format!("{word}-shift-left")),
        SelectWordLeft,
        c,
    ));
    v.push(KeyBinding::new(
        leak(format!("{word}-shift-right")),
        SelectWordRight,
        c,
    ));
    if mac {
        v.push(KeyBinding::new("cmd-left", MoveLineStart, c));
        v.push(KeyBinding::new("cmd-right", MoveLineEnd, c));
        v.push(KeyBinding::new("cmd-shift-left", SelectLineStart, c));
        v.push(KeyBinding::new("cmd-shift-right", SelectLineEnd, c));
        v.push(KeyBinding::new("cmd-shift-up", SelectDocStart, c));
        v.push(KeyBinding::new("cmd-shift-down", SelectDocEnd, c));
        v.push(KeyBinding::new("cmd-enter", PrimaryNewline, c));
    } else {
        let _ = line_mod;
        v.push(KeyBinding::new("ctrl-shift-home", SelectDocStart, c));
        v.push(KeyBinding::new("ctrl-shift-end", SelectDocEnd, c));
        v.push(KeyBinding::new("ctrl-enter", PrimaryNewline, c));
    }
    v
}

/// The editing surface currently shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Live Preview.
    Live,
    /// Source Code Mode (full markup text).
    Source,
}

/// Events emitted to the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorEvent {
    /// The document text changed.
    Edited,
    /// Only the selection changed.
    SelectionChanged,
    /// The editing surface switched.
    ModeChanged(Mode),
    /// A command could not run here; the payload is a localization key.
    Hint(&'static str),
}

/// Theme snapshot the editor paints with (mapped from `sumi-theme` by the app).
#[derive(Clone)]
pub struct EditorStyle {
    /// Block typography and colors.
    pub text: TextViewStyle,
    /// Body font size.
    pub font_size: Pixels,
    /// Body font family (`None` = the UI font).
    pub font_family: Option<SharedString>,
    /// Heading levels (index 0 = H1) drawn with a short centered rule
    /// below them, and the rule color.
    pub short_rules: [bool; 6],
    /// Color of heading rules.
    pub rule: Hsla,
    /// Maximum body width (`None` = full width).
    pub max_width: Option<Pixels>,
    /// Horizontal padding of the body.
    pub padding_x: Pixels,
    /// Vertical padding of the body.
    pub padding_y: Pixels,
    /// Caret color.
    pub caret: Hsla,
    /// Selection background.
    pub selection: Hsla,
    /// Dimmed markup color.
    pub muted: Hsla,
    /// Focus Mode dimmed text (theme token `focus.blurText`).
    pub blur_text: Hsla,
    /// Highlight background.
    pub highlight: Hsla,
    /// Background of document find matches.
    pub find_match: Hsla,
    /// Error color of render diagnostics.
    pub error: Hsla,
    /// Code highlighting colors (the gpui-component highlight theme).
    pub syntax: Arc<HighlightTheme>,
    /// Diagram theme tokens (`docs/design/rendering.md#layout-theme`).
    pub diagram: DiagramOptions,
    /// Localized preview strings.
    pub labels: EditorLabels,
}

impl std::fmt::Debug for EditorStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorStyle")
            .field("font_size", &self.font_size)
            .field("max_width", &self.max_width)
            .finish_non_exhaustive()
    }
}

impl EditorStyle {
    /// Style derived from the current GPUI Kit theme.
    #[must_use]
    pub fn from_app(cx: &App) -> Self {
        let theme = gpui_kit::base::Theme::global(cx);
        let text = TextViewStyle::from_theme(&theme);
        let ui = cx.theme();
        Self {
            caret: text.foreground(),
            selection: text.selection(),
            muted: text.muted_foreground(),
            // Light gray when the theme leaves `focus.blurText` unset.
            blur_text: hsla(0., 0., 0.784, 1.),
            highlight: hsla(0.14, 0.95, 0.55, 0.35),
            find_match: hsla(0.08, 0.95, 0.55, 0.35),
            error: ui.danger,
            syntax: ui.highlight_theme.clone(),
            diagram: DiagramOptions {
                dark: text.is_dark(),
                ..DiagramOptions::default()
            },
            labels: EditorLabels::default(),
            font_size: px(16.),
            font_family: None,
            short_rules: [false; 6],
            rule: text.muted_foreground(),
            max_width: Some(px(860.)),
            padding_x: px(30.),
            padding_y: px(40.),
            text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    epoch: u64,
    expansion: Option<(usize, usize)>,
    caret: usize,
    composition: Option<Composition>,
    /// Derived results committed so far (async renders).
    generation: u64,
    /// Focus Mode (code blocks re-highlight with dimming).
    focus_mode: bool,
}

/// Kind of a derived block in [`Editor::derived_view`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DerivedKind {
    /// Block math.
    Math,
    /// A diagram.
    Diagram,
    /// An HTML block.
    Html,
    /// A highlighted code block.
    Code,
    /// An inline formula.
    InlineMath,
}

/// State of one derived block (see [`Editor::derived_view`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct DerivedInfo {
    /// Leaf key (node identity) of the block's source.
    pub key: u64,
    /// Kind.
    pub kind: DerivedKind,
    /// The source is shown for editing (the selection is inside).
    pub source_shown: bool,
    /// A rendered image (math or diagram) is available.
    pub image: bool,
    /// The current revision is still rendering.
    pub pending: bool,
    /// The current revision has diagnostics.
    pub error: bool,
    /// Highlighted runs (code blocks).
    pub runs: usize,
}

fn render_env(style: &EditorStyle) -> RenderEnv {
    let c = Rgba::from(style.text.foreground());
    RenderEnv {
        math: MathRenderOptions {
            font_size: f32::from(style.font_size),
            color: [c.r, c.g, c.b, c.a],
        },
        diagram: style.diagram.clone(),
    }
}

fn preview_theme(style: &EditorStyle) -> PreviewTheme {
    PreviewTheme {
        foreground: style.text.foreground(),
        muted: style.muted,
        error: style.error,
        border: style.text.border(),
        code_background: style.text.code_background(),
        link: style.text.link(),
        font_size: style.font_size,
        labels: style.labels.clone(),
    }
}

/// Highlight styles of a code block from the committed (or, while
/// re-highlighting, the last) tokens; positions are re-validated against the
/// current code. Unknown languages stay unhighlighted.
fn code_styles(
    styles: &crate::derived::CodeStyles,
    syntax: &HighlightTheme,
    lang: Option<&str>,
    code: &str,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(language) = lang.and_then(sumi_render::code::find_language) else {
        return Vec::new();
    };
    let Some(p) = styles
        .read()
        .ok()
        .and_then(|m| m.get(&code_digest(language, code)).cloned())
    else {
        return Vec::new();
    };
    let Presentation::Code(spans) = &*p else {
        return Vec::new();
    };
    spans
        .iter()
        .filter(|s| {
            s.byte_range.end <= code.len()
                && code.is_char_boundary(s.byte_range.start)
                && code.is_char_boundary(s.byte_range.end)
        })
        .filter_map(|s| syntax.style(s.key).map(|st| (s.byte_range.clone(), st)))
        .collect()
}

type Geometry = Rc<RefCell<HashMap<u64, LeafGeometry>>>;

/// Ordinary typing keeps the caret this far from the viewport edges
/// (`docs/design/editing.md#scroll-guarantees`).
const SCROLL_MARGIN: f32 = 24.;
/// Expansion/collapse delay (`docs/design/editing.md#markup-expansion-conditions`).
const EXPANSION_DELAY: Duration = Duration::from_millis(10);
const BLINK: Duration = Duration::from_millis(500);

/// Owner of the document an editor works on. The application implements it
/// for its document session (file records, disk baseline); the editor only
/// needs the document itself and never touches files.
pub trait DocumentHost: 'static {
    /// The document.
    fn document(&self) -> &Document;
    /// The document, for editing.
    fn document_mut(&mut self) -> &mut Document;
    /// Downcasting support for the application.
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

impl DocumentHost for Document {
    fn document(&self) -> &Document {
        self
    }
    fn document_mut(&mut self) -> &mut Document {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct Host(Box<dyn DocumentHost>);

impl std::ops::Deref for Host {
    type Target = Document;
    fn deref(&self) -> &Document {
        self.0.document()
    }
}

impl std::ops::DerefMut for Host {
    fn deref_mut(&mut self) -> &mut Document {
        self.0.document_mut()
    }
}

/// The editor of one document.
pub struct Editor {
    doc: Host,
    focus: FocusHandle,
    started: Instant,
    mode: Mode,
    source: Option<(Entity<EditorState>, Subscription)>,
    expansion: Option<(usize, usize)>,
    expansion_task: Option<Task<()>>,
    composition: Option<Composition>,
    geometry: Geometry,
    cache: Option<(CacheKey, Rc<ViewModel>, Rc<Rendered>)>,
    goal_x: Option<Pixels>,
    scroll: ScrollHandle,
    autoscroll: bool,
    caret_visible: bool,
    blink: Option<Task<()>>,
    style: EditorStyle,
    drag_anchor: Option<usize>,
    /// The platform input system is being asked to finish its composition.
    ending_composition: bool,
    /// Document find matches to highlight (sorted document ranges).
    find_ranges: Rc<Vec<Range<usize>>>,
    /// Derived rendering: tasks, cache and committed results.
    pub(crate) derived: DerivedStore,
    /// Bounds of rendered blocks whose source is hidden (hit-testing).
    block_bounds: BlockBounds,
    /// Render context with the code highlighter, image resolver and
    /// derived-node renderers; rebuilt when the style changes.
    base_rcx: Option<RenderContext>,
    preview_theme: Arc<PreviewTheme>,
    executor: BackgroundExecutor,
    clock_origin: Instant,
    /// Pending scheduler wake-up.
    wake: Option<(Duration, Task<()>)>,
    /// Focus Mode (`docs/design/interface.md#focus-mode`).
    focus_mode: bool,
    /// Typewriter Mode (`docs/design/interface.md#typewriter-mode`).
    typewriter: Typewriter,
    /// Focus Mode state the code-block highlighter reads.
    code_focus: Arc<Mutex<CodeFocus>>,
    /// Spell checking (`docs/design/settings.md#spell-checking-dictionaries`).
    spelling: spelling::Spelling,
    /// Scroll a range selection into view on the next frame, too.
    reveal: bool,
    pub(crate) emoji_autocomplete: bool,
    pub(crate) completion: Option<Completion>,
}

/// What the code-block highlighter dims in Focus Mode: every code block
/// except the caret line of the focused one (identified by its text).
#[derive(Debug, Clone, Default)]
struct CodeFocus {
    blur: Option<Hsla>,
    keep: Option<(String, Range<usize>)>,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor")
            .field("document", &self.doc.id())
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.source {
            Some((state, _)) => state.read(cx).focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl Editor {
    /// Creates an editor for the document owned by `host`.
    pub fn new(host: impl DocumentHost, style: EditorStyle, cx: &mut Context<'_, Self>) -> Self {
        let doc = Host(Box::new(host));
        let caret = doc.selection().focus;
        let derived = DerivedStore::new(doc.id(), render_env(&style));
        let executor = cx.background_executor().clone();
        let clock_origin = executor.now();
        Self {
            preview_theme: Arc::new(preview_theme(&style)),
            doc,
            focus: cx.focus_handle(),
            started: Instant::now(),
            mode: Mode::Live,
            source: None,
            expansion: Some((caret, caret)),
            expansion_task: None,
            composition: None,
            geometry: Geometry::default(),
            cache: None,
            goal_x: None,
            scroll: ScrollHandle::new(),
            autoscroll: false,
            caret_visible: true,
            blink: None,
            style,
            drag_anchor: None,
            ending_composition: false,
            find_ranges: Rc::default(),
            derived,
            block_bounds: BlockBounds::default(),
            base_rcx: None,
            executor,
            clock_origin,
            wake: None,
            focus_mode: false,
            typewriter: Typewriter::default(),
            code_focus: Arc::default(),
            spelling: spelling::Spelling::default(),
            reveal: false,
            emoji_autocomplete: true,
            completion: None,
        }
    }

    /// The document session.
    #[must_use]
    pub fn document(&self) -> &Document {
        &self.doc
    }

    /// The document owner, for application-level operations (saving).
    pub fn host_mut(&mut self) -> &mut dyn DocumentHost {
        self.doc.0.as_mut()
    }

    /// Mutable access for application-level operations (save bookkeeping,
    /// settings). Text changes must go through [`Self::run`] or
    /// [`Self::apply`] so that views stay consistent.
    pub fn document_mut(&mut self) -> &mut Document {
        &mut self.doc
    }

    /// Current surface.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Replaces the theme snapshot.
    pub fn set_style(&mut self, style: EditorStyle, cx: &mut Context<'_, Self>) {
        self.derived.set_env(render_env(&style));
        self.preview_theme = Arc::new(preview_theme(&style));
        self.style = style;
        self.cache = None;
        self.base_rcx = None;
        self.sync_source_spelling(cx);
        cx.notify();
    }

    /// Replaces the rendering settings from Preferences (diagrams, math
    /// fences, numbering).
    pub fn set_render_settings(&mut self, settings: RenderSettings, cx: &mut Context<'_, Self>) {
        if settings != self.derived.settings() {
            self.derived.set_settings(settings);
            self.cache = None;
            cx.notify();
        }
    }

    /// Whether the document is locked by Read-Only Mode.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.doc.is_read_only()
    }

    /// Read-Only Mode (`docs/design/interface.md#read-only-mode`): the
    /// document rejects every user edit (text, task checkboxes, tables,
    /// images); navigation, find, selection, copy and export stay available.
    /// Markup does not expand while locked
    /// (`docs/design/editing.md#markup-expansion-conditions`).
    pub fn set_read_only(&mut self, on: bool, cx: &mut Context<'_, Self>) {
        if on == self.doc.is_read_only() {
            return;
        }
        if on {
            self.end_composition(cx);
        }
        self.doc.set_read_only(on);
        let sel = self.doc.selection();
        self.expansion = (!on).then(|| (sel.start(), sel.end()));
        self.expansion_task = None;
        if let Some((state, _)) = &self.source {
            state.update(cx, |s, cx| s.set_readonly(on, cx));
        }
        self.cache = None;
        cx.notify();
    }

    /// Whether Focus Mode is on.
    #[must_use]
    pub fn focus_mode(&self) -> bool {
        self.focus_mode
    }

    /// Focus Mode (`docs/design/interface.md#focus-mode`): only the focused
    /// block keeps its color. Presentation only: the document, find results
    /// and export are unaffected.
    pub fn set_focus_mode(&mut self, on: bool, cx: &mut Context<'_, Self>) {
        if on != self.focus_mode {
            self.focus_mode = on;
            self.cache = None;
            cx.notify();
        }
    }

    /// Whether Typewriter Mode is on.
    #[must_use]
    pub fn typewriter_mode(&self) -> bool {
        self.typewriter.enabled
    }

    /// Whether Typewriter Mode keeps the insertion point in the middle.
    pub fn typewriter_keeps_center(&self) -> bool {
        self.typewriter.keep_center
    }

    /// Typewriter Mode (`docs/design/interface.md#typewriter-mode`);
    /// `keep_center` is the "always keep the insertion point in the middle"
    /// preference.
    pub fn set_typewriter_mode(&mut self, on: bool, keep_center: bool, cx: &mut Context<'_, Self>) {
        self.typewriter.set_enabled(on, keep_center);
        self.autoscroll = on;
        cx.notify();
    }

    /// Whether Typewriter Mode centering is paused by a user scroll (tests).
    #[must_use]
    pub fn typewriter_paused(&self) -> bool {
        self.typewriter.paused()
    }

    /// Counters of the derived-rendering tasks (diagnostics and tests).
    #[must_use]
    pub fn derived_stats(&self) -> DerivedStats {
        self.derived.stats()
    }

    /// Brings derived rendering up to the current revision now: collects the
    /// sources and starts due tasks without waiting for the next frame.
    pub fn flush_derived(&mut self, cx: &mut Context<'_, Self>) {
        if self.mode == Mode::Live {
            let _ = self.model();
            self.pump(cx);
        }
    }

    /// The derived blocks of the current view and their state, in document
    /// order (diagnostics and tests).
    pub fn derived_view(&mut self) -> Vec<DerivedInfo> {
        let (model, _) = self.model();
        let mut out = Vec::new();
        let mut stack: Vec<&VBlock> = model.blocks.iter().rev().collect();
        while let Some(b) = stack.pop() {
            match b {
                VBlock::Rendered {
                    key,
                    derived,
                    source,
                } => {
                    let (kind, rk) = match derived {
                        Derived::Math => (DerivedKind::Math, sumi_render::RendererKind::Math),
                        Derived::Diagram(_) => {
                            (DerivedKind::Diagram, sumi_render::RendererKind::Diagram)
                        }
                        Derived::Html => (DerivedKind::Html, sumi_render::RendererKind::Html),
                    };
                    let shown = self.derived.shown(sumi_syntax::NodeId(*key), rk);
                    let image = matches!(
                        shown.presentation.as_deref(),
                        Some(Presentation::Math(_) | Presentation::Diagram(_))
                    );
                    out.push(DerivedInfo {
                        key: *key,
                        kind,
                        source_shown: *source,
                        image,
                        pending: kind != DerivedKind::Html && shown.pending,
                        error: !shown.diagnostics.is_empty(),
                        runs: 0,
                    });
                }
                VBlock::Leaf {
                    key,
                    kind: crate::model::LeafKind::Code { lang },
                } => {
                    let code = &model.leaves[key].projection.text;
                    let runs = code_styles(
                        &self.derived.code_styles(),
                        &self.style.syntax,
                        lang.as_deref(),
                        code,
                    )
                    .len();
                    out.push(DerivedInfo {
                        key: *key,
                        kind: DerivedKind::Code,
                        source_shown: true,
                        image: false,
                        pending: false,
                        error: false,
                        runs,
                    });
                }
                VBlock::Leaf { .. } | VBlock::Rule | VBlock::Table { .. } => {}
                VBlock::Quote(c) | VBlock::Callout(_, c) => stack.extend(c.iter().rev()),
                VBlock::List { items, .. } => {
                    stack.extend(items.iter().rev().flat_map(|(_, c)| c.iter().rev()));
                }
            }
        }
        // Inline formulas, in leaf order.
        for key in &model.order {
            for piece in &model.leaves[key].projection.pieces {
                if let Some(crate::projection::InlineObject::Math { .. }) = &piece.object {
                    let shown = self
                        .derived
                        .inline_math(*key, piece.doc.start)
                        .unwrap_or_default();
                    out.push(DerivedInfo {
                        key: *key,
                        kind: DerivedKind::InlineMath,
                        source_shown: false,
                        image: matches!(shown.presentation.as_deref(), Some(Presentation::Math(_))),
                        pending: shown.pending,
                        error: !shown.diagnostics.is_empty(),
                        runs: 0,
                    });
                }
            }
        }
        out
    }

    /// Milliseconds since the editor was created (history merge clock).
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Focuses the current surface.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        match &self.source {
            Some((state, _)) => state.read(cx).focus_handle(cx).focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    /// Runs a document command on the Live Preview surface.
    pub fn run(&mut self, cmd: &Command, cx: &mut Context<'_, Self>) -> Outcome {
        if self.mode == Mode::Source {
            return Outcome::Noop;
        }
        self.end_composition(cx);
        let now = self.now_ms();
        let outcome = execute(&mut self.doc, cmd, now);
        self.update_completion(cmd, &outcome);
        self.after(&outcome, cx);
        outcome
    }

    /// Applies a raw edit request (window sync, recovery, …).
    ///
    /// # Errors
    /// Returns the transaction error when the request is stale or invalid.
    pub fn apply(
        &mut self,
        req: EditRequest,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), sumi_document::TransactionError> {
        let now = self.now_ms();
        let ev = self.doc.apply(req, now)?;
        self.after(&Outcome::Committed(ev), cx);
        Ok(())
    }

    /// Undo in the current surface's history domain.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some((state, _)) = &self.source {
            let _ = state;
            window.dispatch_action(Box::new(gpui_kit::component::input::Undo), cx);
            return;
        }
        self.end_composition(cx);
        let events = self.doc.undo();
        if !events.is_empty() {
            self.spelling_committed(&events, cx);
            self.edited(cx);
        }
    }

    /// Redo in the current surface's history domain.
    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some((state, _)) = &self.source {
            let _ = state;
            window.dispatch_action(Box::new(gpui_kit::component::input::Redo), cx);
            return;
        }
        self.end_composition(cx);
        let events = self.doc.redo();
        if !events.is_empty() {
            self.spelling_committed(&events, cx);
            self.edited(cx);
        }
    }

    /// Whether an IME composition is in progress.
    #[must_use]
    pub fn has_composition(&self) -> bool {
        self.composition.is_some()
    }

    /// Asks the platform input system to finish the composition: the surface
    /// stops accepting text input for a frame, which makes the IME commit its
    /// candidate through the input handler. Callers continue after the next
    /// frame and use [`Self::end_composition`] as the fallback.
    pub fn request_end_composition(&mut self, cx: &mut Context<'_, Self>) {
        if self.composition.is_some() {
            self.ending_composition = true;
            cx.notify();
        }
    }

    /// Commits an in-progress composition as typed text (before save, close,
    /// switch, export or print; `docs/design/editing.md#ime-composition`).
    pub fn end_composition(&mut self, cx: &mut Context<'_, Self>) {
        self.ending_composition = false;
        if let Some(c) = self.composition.take() {
            self.doc.set_composing(false);
            let now = self.now_ms();
            let outcome = execute(&mut self.doc, &Command::CommitComposition(c.text), now);
            self.after(&outcome, cx);
        }
    }

    /// Commits the current surface so that the document text is final
    /// (save barrier, `docs/design/document.md#content-ready-barriers`).
    pub fn commit_surface(&mut self, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
        if self.source.is_some() {
            self.sync_from_source(cx);
        }
    }

    /// The session was changed outside the editor (reload from disk,
    /// autosave): refresh both surfaces from the document.
    pub fn document_changed(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.composition = None;
        if let Some((state, _)) = &self.source {
            let text = self.doc.text().to_owned();
            let caret = self
                .doc
                .indexed()
                .to_byte(self.doc.selection().focus.min(self.doc.len()));
            state.update(cx, |s, cx| {
                s.set_value(text, window, cx);
                s.set_selected_range(caret..caret, cx);
            });
        }
        self.cache = None;
        self.spelling_reset(cx);
        self.edited(cx);
    }

    // ----- document find (docs/design/workspace.md#document-find) ----------

    /// Snapshot for a find query in the current surface's scope: visible
    /// text in Live Preview, markup text in Source Code Mode.
    #[must_use]
    pub fn search_corpus(&self) -> SearchCorpus {
        let scope = match self.mode {
            Mode::Live => SearchScope::Visible,
            Mode::Source => SearchScope::Markup,
        };
        SearchCorpus::new(&self.doc, scope)
    }

    /// Highlights find matches (sorted, non-overlapping document ranges);
    /// an empty list clears them.
    pub fn set_find_highlights(
        &mut self,
        ranges: Rc<Vec<Range<usize>>>,
        cx: &mut Context<'_, Self>,
    ) {
        self.find_ranges = ranges;
        cx.notify();
    }

    /// The current selection.
    #[must_use]
    pub fn selection(&self) -> Selection {
        self.doc.selection()
    }

    /// Selects a document range and scrolls it into view, in either surface.
    pub fn select(&mut self, sel: Selection, cx: &mut Context<'_, Self>) {
        if let Some((state, _)) = &self.source {
            let text = self.doc.indexed();
            let a = text.to_byte(sel.anchor.min(self.doc.len()));
            let f = text.to_byte(sel.focus.min(self.doc.len()));
            state.update(cx, |s, cx| {
                s.set_selected_range_with_direction(a.min(f)..a.max(f), f < a, cx);
            });
            self.doc.set_selection(sel);
            return;
        }
        self.end_composition(cx);
        self.set_selection(sel, cx);
    }

    /// Replaces document ranges as one undoable step (find Replace / Replace
    /// All). Ranges are document scalar ranges of the current revision;
    /// returns `false` when nothing was applied.
    pub fn replace_ranges(
        &mut self,
        edits: Vec<TextEdit>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(span_start) = edits.iter().map(|e| e.range.start).min() else {
            return false;
        };
        let span_end = edits
            .iter()
            .map(|e| e.range.end)
            .max()
            .unwrap_or(span_start);
        if let Some(state) = self.source.as_ref().map(|(s, _)| s.clone()) {
            // Through the code editor, so its own undo history has the step.
            let chars: Vec<char> = self.doc.text().chars().collect();
            let mut sorted = edits;
            sorted.sort_by_key(|e| e.range.start);
            let mut out = String::new();
            let mut at = span_start;
            for e in &sorted {
                out.extend(&chars[at..e.range.start]);
                out.push_str(&e.text);
                at = e.range.end;
            }
            out.extend(&chars[at..span_end]);
            let text = self.doc.indexed();
            let (a, b) = (text.to_byte(span_start), text.to_byte(span_end));
            state.update(cx, |s, cx| {
                s.set_selected_range(a..b, cx);
                s.replace(out, window, cx);
            });
            self.sync_from_source(cx);
            return true;
        }
        self.end_composition(cx);
        // Caret after the last replacement, in post-edit coordinates.
        let mut sorted: Vec<&TextEdit> = edits.iter().collect();
        sorted.sort_by_key(|e| e.range.start);
        let delta = |e: &TextEdit| e.text.chars().count() as isize - e.range.len() as isize;
        let caret = sorted.last().map_or(span_start, |last| {
            let before: isize = sorted[..sorted.len() - 1].iter().map(|e| delta(e)).sum();
            last.range
                .start
                .saturating_add_signed(before)
                .saturating_add(last.text.chars().count())
        });
        let req = EditRequest {
            base_revision: self.doc.revision(),
            selection_after: Selection::caret(caret),
            edits,
            origin: Origin::Command,
            merge: None,
            replaces_document: false,
        };
        self.apply(req, cx).is_ok()
    }

    fn after(&mut self, outcome: &Outcome, cx: &mut Context<'_, Self>) {
        match outcome {
            Outcome::Committed(ev) => {
                self.spelling_committed(std::slice::from_ref(ev), cx);
                self.edited(cx);
            }
            Outcome::SelectionChanged => self.selection_changed(cx),
            Outcome::Hint(key) => cx.emit(EditorEvent::Hint(key)),
            Outcome::Noop | Outcome::ReadOnly => {}
        }
    }

    fn edited(&mut self, cx: &mut Context<'_, Self>) {
        if self
            .completion
            .as_ref()
            .is_some_and(|c| !c.is_current(&self.doc))
        {
            self.completion = None;
        }
        let sel = self.doc.selection();
        // Text appears immediately; the expansion follows the new selection.
        self.expansion = (!self.doc.is_read_only()).then(|| (sel.start(), sel.end()));
        self.expansion_task = None;
        self.goal_x = None;
        self.autoscroll = true;
        self.caret_visible = true;
        self.typewriter.content_input();
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    fn selection_changed(&mut self, cx: &mut Context<'_, Self>) {
        self.autoscroll = true;
        self.caret_visible = true;
        self.schedule_expansion(cx);
        cx.emit(EditorEvent::SelectionChanged);
        cx.notify();
    }

    /// Expansion follows the selection after a cancellable 10 ms delay, and
    /// not during composition, drag selection or read-only mode.
    fn schedule_expansion(&mut self, cx: &mut Context<'_, Self>) {
        if self.doc.is_read_only() {
            self.expansion = None;
            return;
        }
        if self.drag_anchor.is_some() || self.composition.is_some() {
            return;
        }
        let sel = self.doc.selection();
        let target = (sel.start(), sel.end());
        self.expansion_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EXPANSION_DELAY).await;
            this.update(cx, |e, cx| {
                e.expansion = Some(target);
                cx.notify();
            })
            .ok();
        }));
    }

    fn restart_blink(&mut self, cx: &mut Context<'_, Self>) {
        self.caret_visible = true;
        self.blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                if this
                    .update(cx, |e, cx| {
                        e.caret_visible = !e.caret_visible;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn model(&mut self) -> (Rc<ViewModel>, Rc<Rendered>) {
        let caret = self.doc.selection().focus;
        let sel = self.doc.selection();
        let now = self.now();
        self.derived
            .sync(&self.doc, Some((sel.start(), sel.end())), now);
        let key = CacheKey {
            revision: self.doc.revision(),
            epoch: self.doc.epoch(),
            expansion: self.expansion,
            caret,
            composition: self.composition.clone(),
            generation: self.derived.generation(),
            focus_mode: self.focus_mode,
        };
        if let Some((k, m, r)) = &self.cache
            && *k == key
        {
            return (m.clone(), r.clone());
        }
        let model = Rc::new(ViewModel::build_with(
            &self.doc,
            self.expansion,
            caret,
            self.composition.as_ref(),
            ModelOptions {
                fence: self.derived.settings().fence,
                objects: true,
            },
        ));
        let rendered = Rc::new(render_model_with(
            &model,
            MarkColors {
                muted: self.style.muted,
                highlight: self.style.highlight,
            },
            Some(&DerivedCx {
                store: &self.derived,
                theme: self.preview_theme.clone(),
                bounds: self.block_bounds.clone(),
            }),
        ));
        self.cache = Some((key, model.clone(), rendered.clone()));
        (model, rendered)
    }

    /// Scheduler clock: the executor's (virtual in tests) time since creation.
    fn now(&self) -> Duration {
        self.executor
            .now()
            .saturating_duration_since(self.clock_origin)
    }

    /// Starts due derived-rendering tasks on the background executor and
    /// arms a wake-up for debounced ones; finished work is committed back on
    /// this thread only after the scheduler re-validated its identity
    /// (`docs/design/rendering.md#committing-asynchronous-results`).
    fn pump(&mut self, cx: &mut Context<'_, Self>) {
        let now = self.now();
        let before = self.derived.generation();
        for d in self.derived.dispatch(now) {
            let id = d.id;
            let token = d.token;
            let input = d.input;
            let work = cx
                .background_executor()
                .spawn(async move { crate::derived::run(input, &token) });
            cx.spawn(async move |this, cx| {
                let out = work.await;
                this.update(cx, |e, cx| {
                    if e.derived.complete(id, out) {
                        cx.notify();
                    }
                    e.pump(cx);
                })
                .ok();
            })
            .detach();
        }
        if self.derived.generation() != before {
            cx.notify();
        }
        match self.derived.next_wakeup(now) {
            Some(at) if at > now => {
                if self.wake.as_ref().is_none_or(|(t, _)| *t != at) {
                    let delay = at - now;
                    let task = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(delay).await;
                        this.update(cx, |e, cx| {
                            e.wake = None;
                            e.pump(cx);
                        })
                        .ok();
                    });
                    self.wake = Some((at, task));
                }
            }
            _ => self.wake = None,
        }
    }

    /// The render context: style, code highlighter, image resolver and the
    /// derived-node renderers. Built once per style so that per-block
    /// highlight caches stay valid between frames.
    fn base_render_context(&mut self) -> RenderContext {
        if let Some(r) = &self.base_rcx {
            return r.clone();
        }
        let styles = self.derived.code_styles();
        let syntax = self.style.syntax.clone();
        let remote = self.derived.remote_images();
        let focus = self.code_focus.clone();
        let rcx = RenderContext::new(self.style.text.clone())
            .with_body_font_size(self.style.font_size)
            .on_link_click(|_, _, _, _| {})
            .with_code_block_highlighter(move |block: &CodeBlock| {
                let lang = block.lang();
                let code = block.code();
                let out = code_styles(&styles, &syntax, lang.as_deref(), &code);
                let focus = focus.lock().map(|f| f.clone()).unwrap_or_default();
                match focus.blur {
                    Some(blur) => {
                        let keep = focus
                            .keep
                            .filter(|(text, _)| text.as_str() == code.as_ref())
                            .map(|(_, line)| line);
                        dim_code(out, code.len(), keep, blur)
                    }
                    None => out,
                }
            })
            .with_image_source(move |uri| decode_image(uri.as_ref(), &remote))
            .with_markdown_extensions(Arc::new(crate::preview::extensions()));
        self.base_rcx = Some(rcx.clone());
        rcx
    }

    // ----- selection movement ------------------------------------------------

    /// The code editor of Source Code Mode.
    pub(crate) fn source_state(&self) -> Option<&Entity<EditorState>> {
        self.source.as_ref().map(|(s, _)| s)
    }

    /// Scrolls the moving end of the selection into view.
    pub(crate) fn reveal_selection(&mut self, cx: &mut Context<'_, Self>) {
        self.reveal = true;
        self.autoscroll = true;
        cx.notify();
    }

    /// Changes the selection without scrolling.
    pub(crate) fn select_quietly(&mut self, sel: Selection, cx: &mut Context<'_, Self>) {
        self.set_selection(sel, cx);
        self.autoscroll = false;
    }

    fn set_selection(&mut self, sel: Selection, cx: &mut Context<'_, Self>) {
        self.completion = None;
        self.doc.set_selection(sel);
        self.selection_changed(cx);
    }

    fn move_to(&mut self, pos: usize, extend: bool, cx: &mut Context<'_, Self>) {
        let sel = self.doc.selection();
        let next = if extend {
            Selection::range(sel.anchor, pos)
        } else {
            Selection::caret(pos)
        };
        self.set_selection(next, cx);
        self.reveal = extend;
    }

    fn horizontal(&mut self, forward: bool, word: bool, extend: bool, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
        self.goal_x = None;
        let sel = self.doc.selection();
        if !extend && sel.anchor != sel.focus {
            let pos = if forward { sel.end() } else { sel.start() };
            self.move_to(pos, false, cx);
            return;
        }
        let (model, _) = self.model();
        let Some(key) = model.leaf_at(sel.focus) else {
            return;
        };
        let p = &model.leaves[&key].projection;
        let d = p.to_display(sel.focus);
        let next = step(&p.text, d, forward, word);
        let target = if next == d {
            // Leaf edge: continue in the neighboring leaf.
            match model.neighbor(key, forward) {
                Some(n) => {
                    let r = &model.leaves[&n].projection.doc_range;
                    if forward { r.start } else { r.end }
                }
                None => sel.focus,
            }
        } else {
            let mut t = p.to_doc(next);
            if t == sel.focus {
                let again = step(&p.text, next, forward, word);
                t = p.to_doc(again);
            }
            t
        };
        self.move_to(target, extend, cx);
    }

    fn caret_point(&mut self) -> Option<(Point<Pixels>, Pixels, Bounds<Pixels>)> {
        let (model, _) = self.model();
        let focus = self.doc.selection().focus;
        let key = model.leaf_at(focus)?;
        let p = &model.leaves[&key].projection;
        let geo = self.geometry.borrow();
        let g = geo.get(&key)?;
        Some((
            g.position_for_index(p.to_display(focus)),
            g.line_height(),
            g.bounds(),
        ))
    }

    fn vertical(&mut self, up: bool, extend: bool, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
        let Some((pt, lh, _)) = self.caret_point() else {
            return;
        };
        let x = self.goal_x.unwrap_or(pt.x);
        let y = if up { pt.y - lh * 0.5 } else { pt.y + lh * 1.5 };
        let focus = self.doc.selection().focus;
        let Some(mut target) = self.hit(point(x, y)) else {
            return;
        };
        if target == focus {
            // No progress (e.g. a preview sits between this leaf and the
            // next): go to the leaf edge, then into the neighboring leaf.
            let (model, _) = self.model();
            if let Some(key) = model.leaf_at(focus) {
                let r = &model.leaves[&key].projection.doc_range;
                let edge = if up { r.start } else { r.end };
                target = if edge != focus {
                    edge
                } else if let Some(n) = model.neighbor(key, !up) {
                    let nr = &model.leaves[&n].projection.doc_range;
                    if up { nr.end } else { nr.start }
                } else {
                    focus
                };
            }
        }
        self.move_to(target, extend, cx);
        self.goal_x = Some(x);
    }

    fn line_edge(&mut self, end: bool, extend: bool, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
        self.goal_x = None;
        let Some((pt, lh, bounds)) = self.caret_point() else {
            return;
        };
        let x = if end {
            bounds.right() + px(1.)
        } else {
            bounds.left() - px(1.)
        };
        if let Some(target) = self.hit_in_caret_leaf(point(x, pt.y + lh * 0.5)) {
            self.move_to(target, extend, cx);
        }
    }

    fn doc_edge(&mut self, end: bool, extend: bool, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
        self.goal_x = None;
        let (model, _) = self.model();
        let key = if end {
            model.order.last()
        } else {
            model.order.first()
        };
        let target = key.map_or(if end { self.doc.len() } else { 0 }, |k| {
            let r = &model.leaves[k].projection.doc_range;
            if end { r.end } else { r.start }
        });
        self.move_to(target, extend, cx);
    }

    /// Document offset under a window point: the leaf whose bounds contain
    /// the point, else the vertically (then horizontally) nearest leaf. A
    /// rendered block whose source is hidden counts as one object: its upper
    /// half maps to the start of its source, the lower half to the end.
    pub(crate) fn hit(&mut self, at: Point<Pixels>) -> Option<usize> {
        let (model, _) = self.model();
        let geo = self.geometry.borrow();
        let blocks = self
            .block_bounds
            .lock()
            .map(|b| b.clone())
            .unwrap_or_default();
        let score = |b: Bounds<Pixels>| {
            let dy = if at.y < b.top() {
                f32::from(b.top() - at.y)
            } else if at.y > b.bottom() {
                f32::from(at.y - b.bottom())
            } else {
                0.
            };
            let dx = if at.x < b.left() {
                f32::from(b.left() - at.x)
            } else if at.x > b.right() {
                f32::from(at.x - b.right())
            } else {
                0.
            };
            dy * 10_000. + dx
        };
        let mut best: Option<(f32, u64, bool)> = None;
        for (&key, g) in geo.iter() {
            if !model.leaves.contains_key(&key) {
                continue;
            }
            let s = score(g.bounds());
            if best.is_none_or(|(b, _, _)| s < b) {
                best = Some((s, key, false));
            }
        }
        for (&key, b) in &blocks {
            if !model.leaves.contains_key(&key) || geo.contains_key(&key) {
                continue;
            }
            let s = score(*b);
            if best.is_none_or(|(old, _, _)| s < old) {
                best = Some((s, key, true));
            }
        }
        let (_, key, block) = best?;
        let p = &model.leaves[&key].projection;
        if block {
            let b = blocks[&key];
            return Some(if at.y < b.center().y {
                p.doc_range.start
            } else {
                p.doc_range.end
            });
        }
        let g = &geo[&key];
        let b = g.bounds();
        let clamped = point(at.x, at.y.clamp(b.top(), b.bottom() - px(1.)));
        Some(p.to_doc(g.index_for_position(clamped)))
    }

    fn hit_in_caret_leaf(&mut self, at: Point<Pixels>) -> Option<usize> {
        let (model, _) = self.model();
        let key = model.leaf_at(self.doc.selection().focus)?;
        let geo = self.geometry.borrow();
        let g = geo.get(&key)?;
        Some(
            model.leaves[&key]
                .projection
                .to_doc(g.index_for_position(at)),
        )
    }

    // ----- actions --------------------------------------------------------------

    fn exec(&mut self, cmd: Command, cx: &mut Context<'_, Self>) {
        self.run(&cmd, cx);
    }

    fn on_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        self.end_composition(cx);
        self.completion = None;
        self.goal_x = None;
        let Some(pos) = self.hit(ev.position) else {
            return;
        };
        match ev.click_count {
            2 => {
                self.doc.set_selection(Selection::caret(pos));
                self.exec(Command::SelectWord, cx);
            }
            n if n >= 3 => {
                self.doc.set_selection(Selection::caret(pos));
                self.exec(Command::SelectBlock, cx);
            }
            _ => {
                let anchor = if ev.modifiers.shift {
                    self.doc.selection().anchor
                } else {
                    pos
                };
                self.drag_anchor = Some(anchor);
                self.doc.set_selection(Selection::range(anchor, pos));
                self.autoscroll = false;
                self.caret_visible = true;
                cx.emit(EditorEvent::SelectionChanged);
                cx.notify();
            }
        }
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(anchor) = self.drag_anchor else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let Some(pos) = self.hit(ev.position) {
            self.doc.set_selection(Selection::range(anchor, pos));
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.drag_anchor.take().is_some() {
            self.selection_changed(cx);
        }
    }

    fn selected_text(&self) -> Option<String> {
        let sel = self.doc.selection();
        (sel.start() < sel.end())
            .then(|| self.doc.indexed().slice(sel.start()..sel.end()).to_owned())
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<'_, Self>) {
        if self.doc.is_read_only() {
            return;
        }
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.exec(Command::Backspace, cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            self.exec(Command::PasteText(text), cx);
        }
    }

    // ----- Source Code Mode -----------------------------------------------------

    /// Switches the editing surface. The current surface is committed first;
    /// the new one shows only after that succeeded
    /// (`docs/design/editing.md#surface-switching`).
    pub fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<'_, Self>) {
        if mode == self.mode {
            return;
        }
        match mode {
            Mode::Source => self.enter_source(window, cx),
            Mode::Live => self.exit_source(window, cx),
        }
        cx.emit(EditorEvent::ModeChanged(self.mode));
        cx.notify();
    }

    fn enter_source(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
        self.doc.enter_markup_mode();
        let text = self.doc.text().to_owned();
        let caret = self.doc.indexed().to_byte(self.doc.selection().focus);
        let state = cx.new(|cx| {
            let mut s = EditorState::new(window, cx)
                .language("markdown")
                .line_number(true);
            s.set_value(text, window, cx);
            s.set_selected_range(caret..caret, cx);
            s
        });
        if self.doc.is_read_only() {
            state.update(cx, |s, cx| s.set_readonly(true, cx));
        }
        let sub = cx.subscribe_in(&state, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.sync_from_source(cx);
            }
        });
        state.read(cx).focus_handle(cx).focus(window, cx);
        self.source = Some((state.clone(), sub));
        self.mode = Mode::Source;
        self.source_spelling_opened(&state, cx);
    }

    /// Mirrors Source Code Mode typing into the document (origin "markup
    /// edit", in the source-mode history domain).
    fn sync_from_source(&mut self, cx: &mut Context<'_, Self>) {
        let Some((state, _)) = &self.source else {
            return;
        };
        let state = state.read(cx);
        let value = state.value().to_string();
        let cursor_byte = state.cursor();
        if value == self.doc.text() {
            return;
        }
        let (start, old_end, replacement) = minimal_diff(self.doc.text(), &value);
        let cursor = sumi_text::byte_to_scalar(&value, cursor_byte.min(value.len()));
        let req = EditRequest {
            base_revision: self.doc.revision(),
            edits: vec![TextEdit::new(start..old_end, replacement)],
            selection_after: Selection::caret(cursor),
            origin: Origin::MarkupEdit,
            merge: None,
            replaces_document: false,
        };
        let now = self.now_ms();
        if let Ok(ev) = self.doc.apply(req, now) {
            self.spelling_committed(&[ev], cx);
            cx.emit(EditorEvent::Edited);
        }
    }

    fn exit_source(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.sync_from_source(cx);
        if let Some((state, _)) = self.source.take() {
            let state = state.read(cx);
            let value = state.value().to_string();
            let cursor = sumi_text::byte_to_scalar(&value, state.cursor().min(value.len()));
            let len = self.doc.len();
            self.doc.set_selection(Selection::caret(cursor.min(len)));
        }
        let now = self.now_ms();
        self.doc.exit_markup_mode(now);
        self.mode = Mode::Live;
        self.cache = None;
        let sel = self.doc.selection();
        self.expansion = Some((sel.start(), sel.end()));
        self.autoscroll = true;
        self.focus.focus(window, cx);
    }

    /// Tells the code-block highlighter what Focus Mode dims: all code
    /// except the caret line of the focused code block.
    fn update_code_focus(&self, model: &ViewModel, focus_leaf: Option<u64>, caret: usize) {
        let next = if self.focus_mode {
            let keep = focus_leaf
                .and_then(|k| model.leaves.get(&k))
                .filter(|leaf| matches!(leaf.kind, LeafKind::Code { .. }))
                .map(|leaf| {
                    let p = &leaf.projection;
                    (p.text.clone(), line_range(&p.text, p.to_display(caret)))
                });
            CodeFocus {
                blur: Some(self.style.blur_text),
                keep,
            }
        } else {
            CodeFocus::default()
        };
        if let Ok(mut f) = self.code_focus.lock() {
            *f = next;
        }
    }

    fn render_source(&self, state: &Entity<EditorState>) -> AnyElement {
        crate::tools::source_actions(div().id("sumi-source"))
            .key_context(crate::tools::SOURCE_CONTEXT)
            .size_full()
            .flex()
            .justify_center()
            .child(
                {
                    let d = div().size_full();
                    match self.style.max_width {
                        Some(w) => d.max_w(w),
                        None => d,
                    }
                }
                .px(self.style.padding_x)
                .py(self.style.padding_y)
                .child(self.source_editor(state)),
            )
            .into_any_element()
    }
}

/// Opacity of images, SVG and rendered blocks outside the focused block in
/// Focus Mode.
const FOCUS_MEDIA_OPACITY: f32 = 0.5;

/// Whether Focus Mode makes the root block `b` semi-transparent: it does
/// not hold the focused leaf and shows an image or a rendered block.
fn dims_media(model: &ViewModel, b: &VBlock, focus: Option<u64>) -> bool {
    fn leaf(model: &ViewModel, key: u64, focus: Option<u64>, media: &mut bool) -> bool {
        if model.leaves.get(&key).is_some_and(|l| {
            l.projection
                .pieces
                .iter()
                .any(|p| matches!(p.object, Some(InlineObject::Image { .. })))
        }) {
            *media = true;
        }
        Some(key) == focus
    }
    fn walk(model: &ViewModel, b: &VBlock, focus: Option<u64>, media: &mut bool) -> bool {
        match b {
            VBlock::Leaf { key, .. } => leaf(model, *key, focus, media),
            VBlock::Rendered { key, .. } => {
                *media = true;
                Some(*key) == focus
            }
            VBlock::Quote(c) | VBlock::Callout(_, c) => c
                .iter()
                .fold(false, |f, c| walk(model, c, focus, media) | f),
            VBlock::List { items, .. } => items
                .iter()
                .flat_map(|(_, c)| c)
                .fold(false, |f, c| walk(model, c, focus, media) | f),
            VBlock::Table { rows, .. } => rows
                .iter()
                .flatten()
                .fold(false, |f, k| leaf(model, *k, focus, media) | f),
            VBlock::Rule => false,
        }
    }
    let mut media = false;
    let focused = walk(model, b, focus, &mut media);
    media && !focused
}

/// Next/previous grapheme (or word) boundary in display bytes.
fn step(text: &str, at: usize, forward: bool, word: bool) -> usize {
    let scalar = sumi_text::byte_to_scalar(text, at);
    let next = match (forward, word) {
        (true, false) => sumi_text::next_grapheme_boundary(text, scalar),
        (false, false) => sumi_text::prev_grapheme_boundary(text, scalar),
        (true, true) => sumi_text::next_word_boundary(text, scalar),
        (false, true) => sumi_text::prev_word_boundary(text, scalar),
    };
    sumi_text::scalar_to_byte(text, next)
}

macro_rules! bind {
    ($el:expr, $cx:expr, $($action:ident => |$this:ident, $window:ident, $c:ident| $body:expr),* $(,)?) => {
        $el$(.on_action($cx.listener(|$this: &mut Editor, _: &$action, $window: &mut Window, $c: &mut Context<'_, Editor>| { $body; })))*
    };
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if let Some((state, _)) = &self.source {
            return self.render_source(state);
        }
        if self.blink.is_none() {
            self.restart_blink(cx);
        }
        let (model, rendered) = self.model();
        self.pump(cx);
        let sel = self.doc.selection();
        let focus_leaf = self.focus_mode.then(|| model.leaf_at(sel.focus)).flatten();
        self.update_code_focus(&model, focus_leaf, sel.focus);
        let mut rcx = rendered.apply(self.base_render_context());
        if self.focus_mode {
            // Every text leaf but the focused one takes the dimmed color;
            // code blocks are dimmed by the highlighter (current line kept).
            for (key, leaf) in &model.leaves {
                if Some(*key) != focus_leaf && !matches!(leaf.kind, LeafKind::Code { .. }) {
                    rcx = rcx
                        .with_foreground_ranges(*key, vec![(0..usize::MAX, self.style.blur_text)]);
                }
            }
        }
        let refs: Vec<&BlockNode> = rendered.blocks.iter().collect();
        let children: Vec<AnyElement> = refs
            .iter()
            .enumerate()
            .map(|(ix, block)| {
                let flow = FlowPosition::at(&refs, ix, ix + 1 == refs.len());
                let id = crate::model_block_id(&model, ix);
                let element = block.render_with_id(id, flow, &rcx, window, cx);
                let short_rule = match model.blocks.get(ix) {
                    Some(VBlock::Leaf {
                        kind: LeafKind::Heading(level),
                        ..
                    }) => self
                        .style
                        .short_rules
                        .get(usize::from(level.saturating_sub(1)))
                        .copied()
                        .unwrap_or(false),
                    _ => false,
                };
                // Focus Mode: images, SVG and rendered blocks outside the
                // focused block become semi-transparent.
                let element = match model.blocks.get(ix) {
                    Some(b) if self.focus_mode && dims_media(&model, b, focus_leaf) => div()
                        .opacity(FOCUS_MEDIA_OPACITY)
                        .child(element)
                        .into_any_element(),
                    _ => element,
                };
                if short_rule {
                    // A short centered rule under the heading (theme token).
                    div()
                        .child(element)
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .pb_2()
                                .child(div().w(rems(4.)).h(px(1.)).bg(self.style.rule)),
                        )
                        .into_any_element()
                } else {
                    element
                }
            })
            .collect();

        let mut decorations: HashMap<u64, Vec<(Range<usize>, Hsla)>> = HashMap::new();
        for (key, range) in model.selection_ranges(sel.start()..sel.end()) {
            decorations
                .entry(key)
                .or_default()
                .push((range, self.style.selection));
        }
        for (key, range) in model.ranges_in_leaves(&self.find_ranges) {
            decorations
                .entry(key)
                .or_default()
                .push((range, self.style.find_match));
        }
        let focused = self.focus.is_focused(window);
        let caret = (focused && self.caret_visible && sel.anchor == sel.focus)
            .then(|| {
                let key = model.leaf_at(sel.focus)?;
                let p = &model.leaves[&key].projection;
                let mut at = p.to_display(sel.focus);
                if let Some(c) = &self.composition {
                    at += c.selected.end.min(c.text.len());
                }
                Some((key, at))
            })
            .flatten();

        // Scrolling and the completion list also need the position while the
        // caret itself is not drawn (blinking, range selection).
        let focus_at = model.leaf_at(sel.focus).map(|key| {
            let mut at = model.leaves[&key].projection.to_display(sel.focus);
            if let Some(c) = &self.composition {
                at += c.selected.end.min(c.text.len());
            }
            (key, at)
        });
        let reveal = std::mem::take(&mut self.reveal) || sel.anchor == sel.focus;
        let popup = focused.then(|| self.render_completion(cx)).flatten();
        let element = EditorElement {
            editor: cx.entity(),
            child: Some(div().w_full().children(children).into_any_element()),
            decorations,
            caret,
            caret_color: self.style.caret,
            misspelled: self.spelling_ranges(&model),
            misspelled_color: self.style.error,
            focus_at,
            popup,
            geometry: self.geometry.clone(),
            block_bounds: self.block_bounds.clone(),
            focus: self.focus.clone(),
            autoscroll: std::mem::take(&mut self.autoscroll) && reveal,
            scroll: self.scroll.clone(),
            typewriter: self.typewriter,
        };

        let root = div()
            .id("sumi-live")
            .key_context(if self.completion.is_some() {
                COMPLETION_CONTEXT
            } else {
                CONTEXT
            })
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(|e, _: &ScrollEvent, _, _| {
                e.typewriter.user_scrolled();
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste));
        let root = bind!(root, cx,
            MoveLeft => |e, _w, c| e.horizontal(false, false, false, c),
            MoveRight => |e, _w, c| e.horizontal(true, false, false, c),
            SelectLeft => |e, _w, c| e.horizontal(false, false, true, c),
            SelectRight => |e, _w, c| e.horizontal(true, false, true, c),
            MoveWordLeft => |e, _w, c| e.horizontal(false, true, false, c),
            MoveWordRight => |e, _w, c| e.horizontal(true, true, false, c),
            SelectWordLeft => |e, _w, c| e.horizontal(false, true, true, c),
            SelectWordRight => |e, _w, c| e.horizontal(true, true, true, c),
            CloseCompletion => |e, _w, c| e.close_completion(c),
            MoveUp => |e, _w, c| if !e.step_completion(-1, c) { e.vertical(true, false, c) },
            MoveDown => |e, _w, c| if !e.step_completion(1, c) { e.vertical(false, false, c) },
            SelectUp => |e, _w, c| e.vertical(true, true, c),
            SelectDown => |e, _w, c| e.vertical(false, true, c),
            MoveLineStart => |e, _w, c| e.line_edge(false, false, c),
            MoveLineEnd => |e, _w, c| e.line_edge(true, false, c),
            SelectLineStart => |e, _w, c| e.line_edge(false, true, c),
            SelectLineEnd => |e, _w, c| e.line_edge(true, true, c),
            MoveDocStart => |e, _w, c| e.doc_edge(false, false, c),
            MoveDocEnd => |e, _w, c| e.doc_edge(true, false, c),
            SelectDocStart => |e, _w, c| e.doc_edge(false, true, c),
            SelectDocEnd => |e, _w, c| e.doc_edge(true, true, c),
            Newline => |e, _w, c| if !e.confirm_completion(c) { e.exec(Command::Enter, c) },
            SoftNewline => |e, _w, c| e.exec(Command::ShiftEnter, c),
            PrimaryNewline => |e, _w, c| e.exec(Command::PrimaryEnter, c),
            Backspace => |e, _w, c| e.exec(Command::Backspace, c),
            Delete => |e, _w, c| e.exec(Command::Delete, c),
            Indent => |e, _w, c| if !e.confirm_completion(c) { e.exec(Command::Tab, c) },
            Outdent => |e, _w, c| e.exec(Command::ShiftTab, c),
            SelectAll => |e, _w, c| e.exec(Command::SelectAll, c),
            Undo => |e, w, c| e.undo(w, c),
            Redo => |e, w, c| e.redo(w, c),
        );

        // Typewriter Mode: scrollable padding so the first and last lines
        // can reach the middle of the viewport.
        let extra = if self.typewriter.enabled {
            let view = self.scroll.bounds().size.height;
            let view = if view > px(0.) {
                view
            } else {
                window.viewport_size().height
            };
            view / 2.
        } else {
            px(0.)
        };
        let mut body = div()
            .w_full()
            .px(self.style.padding_x)
            .pt(self.style.padding_y + extra)
            .pb(self.style.padding_y + extra);
        if let Some(w) = self.style.max_width {
            body = body.max_w(w + self.style.padding_x * 2.);
        }
        root.child(div().w_full().flex().justify_center().child({
            let body = body.text_size(self.style.font_size);
            match &self.style.font_family {
                Some(family) => body.font_family(family.clone()),
                None => body,
            }
            .child(element)
        }))
        .into_any_element()
    }
}

/// Custom element wrapping the rendered blocks: collects leaf geometry during
/// prepaint, registers the platform input handler and paints the caret.
struct EditorElement {
    editor: Entity<Editor>,
    child: Option<AnyElement>,
    decorations: HashMap<u64, Vec<(Range<usize>, Hsla)>>,
    caret: Option<(u64, usize)>,
    caret_color: Hsla,
    /// Misspelled display ranges per leaf.
    misspelled: Rc<Vec<(u64, Range<usize>)>>,
    misspelled_color: Hsla,
    /// Leaf and display position of the moving end of the selection.
    focus_at: Option<(u64, usize)>,
    /// Completion list drawn at `focus_at`.
    popup: Option<AnyElement>,
    geometry: Geometry,
    block_bounds: BlockBounds,
    focus: FocusHandle,
    autoscroll: bool,
    scroll: ScrollHandle,
    typewriter: Typewriter,
}

impl Element for EditorElement {
    type RequestLayoutState = AnyElement;
    type PrepaintState = Option<Bounds<Pixels>>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self
            .child
            .take()
            .unwrap_or_else(|| div().into_any_element());
        let id = child.request_layout(window, cx);
        (id, child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let decorations = std::mem::take(&mut self.decorations);
        if let Ok(mut b) = self.block_bounds.lock() {
            b.clear();
        }
        let (_, geo) = collect_leaf_geometry(decorations, || child.prepaint(window, cx));
        let caret = self.caret.and_then(|(key, at)| {
            let g = geo.get(&key)?;
            let p = g.position_for_index(at);
            Some(Bounds::new(p, size(px(2.), g.caret_height())))
        });
        let caret_line = self.focus_at.and_then(|(key, at)| {
            let g = geo.get(&key)?;
            Some(Bounds::new(
                g.position_for_index(at),
                size(px(1.), g.line_height()),
            ))
        });
        *self.geometry.borrow_mut() = geo;
        if let (Some(popup), Some(line)) = (self.popup.take(), caret_line) {
            crate::completion::place_popup(popup, line, window, cx);
        }
        if self.autoscroll
            && let Some(c) = caret_line
        {
            let view = self.scroll.bounds();
            let mut offset = self.scroll.offset();
            if let Some(y) = self.typewriter.scroll_target(
                (f32::from(c.top()), f32::from(c.bottom())),
                (f32::from(view.top()), f32::from(view.bottom())),
                SCROLL_MARGIN,
                f32::from(offset.y),
            ) {
                offset.y = px(y);
                self.scroll.set_offset(offset);
                window.refresh();
            }
        }
        caret
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        caret: &mut Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
        spelling::paint_underlines(
            &self.misspelled,
            &self.geometry,
            self.misspelled_color,
            window,
        );
        window.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        if let Some(rect) = caret.take() {
            window.paint_quad(fill(rect, self.caret_color));
        }
    }
}

// ----- platform text input (IME) --------------------------------------------------

fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

fn utf16_to_byte(s: &str, utf16: usize) -> usize {
    let mut u = 0;
    for (b, c) in s.char_indices() {
        if u >= utf16 {
            return b;
        }
        u += c.len_utf16();
    }
    s.len()
}

fn byte_to_utf16(s: &str, byte: usize) -> usize {
    utf16_len(&s[..byte.min(s.len())])
}

/// The text the platform input system sees: the source of the leaf holding
/// the caret, with the composition inserted at the caret.
struct InputSpace {
    base: usize,
    text: String,
    /// Byte offset of the caret (= composition start) in `text`.
    caret: usize,
    comp_len: usize,
}

impl Editor {
    fn input_space(&mut self) -> InputSpace {
        let (model, _) = self.model();
        let focus = self.doc.selection().focus;
        let range = model.leaf_at(focus).map_or(focus..focus, |k| {
            model.leaves[&k].projection.doc_range.clone()
        });
        let range = range.start.min(focus)..range.end.max(focus);
        let mut text = self.doc.indexed().slice(range.clone()).to_owned();
        let caret = sumi_text::scalar_to_byte(&text, focus - range.start);
        let comp_len = self.composition.as_ref().map_or(0, |c| c.text.len());
        if let Some(c) = &self.composition {
            text.insert_str(caret, &c.text);
        }
        InputSpace {
            base: range.start,
            text,
            caret,
            comp_len,
        }
    }

    /// Document offset of a byte offset in the input space (inside the
    /// composition maps to the caret).
    fn space_to_doc(&self, s: &InputSpace, byte: usize) -> usize {
        let b = if byte <= s.caret {
            byte
        } else if byte <= s.caret + s.comp_len {
            s.caret
        } else {
            byte - s.comp_len
        };
        let mut real = s.text.clone();
        real.replace_range(s.caret..s.caret + s.comp_len, "");
        s.base + sumi_text::byte_to_scalar(&real, b.min(real.len()))
    }

    fn doc_range_from_utf16(&mut self, range: &Range<usize>) -> Range<usize> {
        let s = self.input_space();
        let a = utf16_to_byte(&s.text, range.start);
        let b = utf16_to_byte(&s.text, range.end);
        self.space_to_doc(&s, a)..self.space_to_doc(&s, b)
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<'_, Self>,
    ) -> Option<String> {
        let s = self.input_space();
        let len = utf16_len(&s.text);
        let r = range.start.min(len)..range.end.min(len);
        *adjusted = Some(r.clone());
        let a = utf16_to_byte(&s.text, r.start);
        let b = utf16_to_byte(&s.text, r.end);
        Some(s.text[a..b].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        let s = self.input_space();
        if let Some(c) = &self.composition {
            let start = byte_to_utf16(&s.text, s.caret);
            let sel = c.selected.start.min(c.text.len())..c.selected.end.min(c.text.len());
            return Some(UTF16Selection {
                range: start + byte_to_utf16(&c.text, sel.start)
                    ..start + byte_to_utf16(&c.text, sel.end),
                reversed: false,
            });
        }
        let sel = self.doc.selection();
        let to = |doc: usize| {
            let d = doc.clamp(s.base, s.base + sumi_text::scalar_len(&s.text));
            byte_to_utf16(&s.text, sumi_text::scalar_to_byte(&s.text, d - s.base))
        };
        Some(UTF16Selection {
            range: to(sel.start())..to(sel.end()),
            reversed: sel.focus < sel.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<'_, Self>) -> Option<Range<usize>> {
        let c = self.composition.as_ref()?;
        let focus = self.doc.selection().focus;
        let leaf_start = self
            .cache
            .as_ref()
            .and_then(|(_, m, _)| {
                m.leaf_at(focus)
                    .map(|k| m.leaves[&k].projection.doc_range.start)
            })
            .unwrap_or(focus)
            .min(focus);
        let before = self.doc.indexed().slice(leaf_start..focus);
        let start = utf16_len(before);
        Some(start..start + utf16_len(&c.text))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.end_composition(cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.mode != Mode::Live {
            return;
        }
        if self.composition.take().is_some() {
            self.ending_composition = false;
            self.doc.set_composing(false);
            self.exec(Command::CommitComposition(text.to_owned()), cx);
            return;
        }
        if text.is_empty() || text.chars().all(char::is_control) {
            return;
        }
        if let Some(r) = range {
            let doc_range = self.doc_range_from_utf16(&r);
            let sel = self.doc.selection();
            if doc_range != (sel.start()..sel.end()) {
                self.doc
                    .set_selection(Selection::range(doc_range.start, doc_range.end));
            }
        }
        self.exec(Command::InsertText(text.to_owned()), cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.mode != Mode::Live || self.doc.is_read_only() {
            return;
        }
        if new_text.is_empty() {
            // Cancelled: restore the pre-composition state.
            if self.composition.take().is_some() {
                self.doc.set_composing(false);
            }
            cx.notify();
            return;
        }
        if self.composition.is_none() {
            if let Some(r) = range {
                let doc_range = self.doc_range_from_utf16(&r);
                if !doc_range.is_empty() {
                    self.doc
                        .set_selection(Selection::range(doc_range.start, doc_range.end));
                }
            }
            self.doc.set_composing(true);
        }
        let selected = new_selected.map_or(new_text.len()..new_text.len(), |r| {
            utf16_to_byte(new_text, r.start)..utf16_to_byte(new_text, r.end)
        });
        self.composition = Some(Composition {
            text: new_text.to_owned(),
            selected,
        });
        self.caret_visible = true;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        let s = self.input_space();
        let byte = utf16_to_byte(&s.text, range_utf16.start);
        let (model, _) = self.model();
        let focus = self.doc.selection().focus;
        let key = model.leaf_at(focus)?;
        let p = &model.leaves[&key].projection;
        let display =
            if self.composition.is_some() && byte >= s.caret && byte <= s.caret + s.comp_len {
                p.to_display(focus) + (byte - s.caret)
            } else {
                p.to_display(self.space_to_doc(&s, byte))
            };
        let geo = self.geometry.borrow();
        let g = geo.get(&key)?;
        let pt = g.position_for_index(display.min(g.len()));
        Some(Bounds::new(pt, size(px(1.), g.line_height())))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<'_, Self>) -> bool {
        !self.ending_composition && !self.doc.is_read_only()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<'_, Self>,
    ) -> Option<usize> {
        let doc = self.hit(at)?;
        let s = self.input_space();
        let end = s.base + sumi_text::scalar_len(&s.text);
        if doc < s.base || doc > end {
            return None;
        }
        let real: String = {
            let mut t = s.text.clone();
            t.replace_range(s.caret..s.caret + s.comp_len, "");
            t
        };
        Some(byte_to_utf16(
            &real,
            sumi_text::scalar_to_byte(&real, doc - s.base),
        ))
    }
}
