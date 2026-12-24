//! Derived rendering in Live Preview (`docs/architecture.md#rendering-pipeline`,
//! `docs/design/rendering.md`): collects the document's math, diagram,
//! code, HTML and remote-image sources, keeps one valid-version task per node
//! in `sumi-render`'s [`Scheduler`], reuses results from the
//! [`PresentationCache`], and commits finished work only after re-checking
//! document, epoch, node revision and theme revision. All rendering rules stay
//! in `sumi-render`; this module only owns the per-editor task state and turns
//! SVG output into GPUI images. Execution is injected by the editor (GPUI's
//! background executor); everything here is synchronous and testable.

use gpui_kit::{Image, ImageFormat};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use sumi_document::{Document, DocumentId};
use sumi_render::code::{FenceKind, FenceOptions, HighlightSpan, Language, classify_fence};
use sumi_render::diagram::{
    DiagramBudget, DiagramCancel, DiagramError, DiagramLanguage, DiagramOptions, render_diagram,
};
use sumi_render::html::{HtmlFragment, HtmlNode, Tag, parse_fragment};
use sumi_render::image::{ResolveContext, Resolved, resolve_image};
use sumi_render::math::{
    MATH_PREVIEW_DEBOUNCE, MathRender, MathRenderOptions, MathSettings, MathSource,
    PreparedFormula, prepare_document, render_task,
};
use sumi_render::{
    CacheKey, CacheWeight, CancellationToken, Completion, DiagnosticSeverity, Dispatch,
    DisplayMode, Epoch, LogicalSize, NodeRevision, PRESENTATION_CACHE_BUDGET, PresentationCache,
    PreviewSlot, Priority, RenderDiagnostic, RendererKind, Scheduler, TaskFailure, TaskId,
    TaskIdentity, TaskOutput, TaskRequest, TaskState, ThemeRevision, digest,
};
use sumi_syntax::{BlockKind, InlineKind, InlineToken, NodeId, block_inlines};
use sumi_text::ScalarIndex;

use crate::html_inline::{HtmlTag, classify_tag};

/// Node identities of inline formulas carry this bit (inline math has no
/// block node of its own): `leaf << 12 | ordinal`.
const INLINE_MATH: u64 = 1 << 62;
/// Node identities of remote image downloads carry this bit.
const REMOTE_IMAGE: u64 = 1 << 61;
/// Trailing debounce of diagram previews while their code is edited
/// (`docs/design/rendering.md#editing-preview`).
pub const DIAGRAM_PREVIEW_DEBOUNCE: Duration = Duration::from_millis(200);
/// Largest remote image accepted.
const MAX_REMOTE_IMAGE: u64 = 32 * 1024 * 1024;

/// Effective rendering settings from Preferences.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderSettings {
    /// Which fences leave the code renderer (diagrams, math fences).
    pub fence: FenceOptions,
    /// Math numbering and packages.
    pub math: MathSettings,
}

/// Theme-dependent inputs of the renderers.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RenderEnv {
    /// Math font size and color.
    pub math: MathRenderOptions,
    /// Diagram theme tokens.
    pub diagram: DiagramOptions,
}

impl RenderEnv {
    fn revision(&self) -> ThemeRevision {
        ThemeRevision(digest(&format!("{:?}|{:?}", self.math, self.diagram)))
    }
}

/// A finished, reusable presentation.
#[derive(Debug)]
pub enum Presentation {
    /// A typeset formula as SVG images.
    Math(Box<MathImage>),
    /// A diagram as an SVG image.
    Diagram(DiagramImage),
    /// Highlight tokens of a code block.
    Code(Vec<HighlightSpan>),
    /// A downloaded remote image.
    Image(Arc<Image>),
}

/// A formula ready to draw.
#[derive(Debug)]
pub struct MathImage {
    /// The typeset result (sizes in em).
    pub render: MathRender,
    /// The formula SVG.
    pub image: Arc<Image>,
    /// The number / tag SVG.
    pub tag: Option<Arc<Image>>,
    /// Pixels per em it was typeset at.
    pub font_size: f32,
}

/// A diagram ready to draw.
#[derive(Debug)]
pub struct DiagramImage {
    /// Logical width in pixels.
    pub width: f64,
    /// Logical height in pixels.
    pub height: f64,
    /// The sanitized SVG.
    pub image: Arc<Image>,
}

impl CacheWeight for Presentation {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + match self {
                Self::Math(m) => {
                    m.render.weight()
                        + m.image.bytes().len()
                        + m.tag.as_ref().map_or(0, |t| t.bytes().len())
                }
                Self::Diagram(d) => d.image.bytes().len(),
                Self::Code(spans) => spans.len() * std::mem::size_of::<HighlightSpan>(),
                Self::Image(i) => i.bytes().len(),
            }
    }
}

/// What a derived node shows now (`docs/design/rendering.md#error-presentation`).
#[derive(Debug, Clone, Default)]
pub struct Shown {
    /// Presentation to draw (possibly of an older revision); `None`: draw
    /// the source text, never a blank.
    pub presentation: Option<Arc<Presentation>>,
    /// The current revision is still being rendered.
    pub pending: bool,
    /// The current revision failed and an older result is shown.
    pub not_updated: bool,
    /// Diagnostics for the current revision.
    pub diagnostics: Vec<RenderDiagnostic>,
}

/// A remote image download.
#[derive(Debug, Clone)]
pub enum RemoteImage {
    /// Downloading.
    Loading,
    /// Downloaded.
    Ready(Arc<Image>),
    /// Failed; the reference is kept.
    Failed,
}

/// Remote images by URL, shared with the image resolver of the render context.
pub type RemoteImages = Arc<RwLock<HashMap<String, RemoteImage>>>;
/// Highlight results by `(language, code)` digest, shared with the code
/// block highlighter of the render context.
pub type CodeStyles = Arc<RwLock<HashMap<u64, Arc<Presentation>>>>;

/// Digest under which a code block's highlight tokens are looked up.
#[must_use]
pub fn code_digest(language: &Language, code: &str) -> u64 {
    digest(&(language.id, code))
}

/// Executor input of one task.
#[derive(Debug)]
pub enum Job {
    /// Typeset a prepared formula.
    Math(Box<PreparedFormula>, MathRenderOptions),
    /// Render a diagram.
    Diagram(DiagramLanguage, String, Box<DiagramOptions>, DiagramCancel),
    /// Highlight code.
    Code(&'static Language, String),
    /// Download a remote image.
    Remote(String),
}

/// Runs a task on a background thread. Pure apart from network access for
/// [`Job::Remote`]; a panicking renderer becomes an error diagnostic.
pub fn run(job: Job, token: &CancellationToken) -> Result<TaskOutput<Presentation>, TaskFailure> {
    let run = std::panic::AssertUnwindSafe(|| run_inner(job, token));
    std::panic::catch_unwind(run).unwrap_or_else(|_| {
        Err(failure(diagnostic(
            "render.internal",
            "renderer failed".into(),
        )))
    })
}

fn run_inner(job: Job, token: &CancellationToken) -> Result<TaskOutput<Presentation>, TaskFailure> {
    match job {
        Job::Math(formula, options) => render_task(&formula, &options).map(|out| {
            let image = svg_image(&out.presentation.formula.svg);
            let tag = out
                .presentation
                .tag
                .as_ref()
                .map(|(_, b)| svg_image(&b.svg));
            TaskOutput {
                presentation: Presentation::Math(Box::new(MathImage {
                    render: out.presentation,
                    image,
                    tag,
                    font_size: options.font_size,
                })),
                diagnostics: out.diagnostics,
                dependencies: out.dependencies,
                size: out.size,
                resources: out.resources,
            }
        }),
        Job::Diagram(language, source, options, cancel) => {
            match render_diagram(
                language,
                &source,
                &options,
                &DiagramBudget::default(),
                &cancel,
            ) {
                Ok(d) => Ok(TaskOutput::new(
                    Presentation::Diagram(DiagramImage {
                        width: d.width,
                        height: d.height,
                        image: svg_image(&d.svg),
                    }),
                    LogicalSize {
                        width: d.width,
                        height: d.height,
                        depth: 0.0,
                    },
                )),
                Err(e) => Err(failure(diagram_diagnostic(&e))),
            }
        }
        Job::Code(language, code) => {
            let (spans, _) =
                sumi_render::code::highlight_cancellable(language, &code, || token.is_cancelled());
            Ok(TaskOutput::new(
                Presentation::Code(spans),
                LogicalSize::default(),
            ))
        }
        Job::Remote(url) => match fetch(&url) {
            Ok(image) => Ok(TaskOutput::new(
                Presentation::Image(image),
                LogicalSize::default(),
            )),
            Err(message) => Err(failure(diagnostic("image.load_failed", message))),
        },
    }
}

fn svg_image(svg: &str) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.as_bytes().to_vec()))
}

fn diagnostic(code: &'static str, message: String) -> RenderDiagnostic {
    RenderDiagnostic {
        severity: DiagnosticSeverity::Error,
        code,
        message,
        range: None,
        line_column: None,
    }
}

fn failure(d: RenderDiagnostic) -> TaskFailure {
    TaskFailure {
        diagnostics: vec![d],
        resources: Vec::new(),
    }
}

/// The diagnostic shown inside a diagram block for a render error.
#[must_use]
pub fn diagram_diagnostic(e: &DiagramError) -> RenderDiagnostic {
    let code = match e {
        DiagramError::Syntax { .. } => "diagram.syntax",
        DiagramError::UnknownType { .. } => "diagram.unknown_type",
        DiagramError::TooLarge { .. } => "diagram.too_large",
        DiagramError::Timeout => "diagram.timeout",
        DiagramError::Cancelled => "diagram.cancelled",
        DiagramError::Internal(_) => "diagram.internal",
    };
    let mut d = diagnostic(code, e.to_string());
    if let DiagramError::Syntax {
        location: Some(l), ..
    } = e
    {
        d.range = Some(l.start..l.end);
        d.line_column = Some((l.line, l.column));
    }
    d
}

/// Detects the format of downloaded image bytes.
#[must_use]
pub fn sniff_image(bytes: &[u8]) -> Option<ImageFormat> {
    let starts = |p: &[u8]| bytes.starts_with(p);
    if starts(b"\x89PNG") {
        Some(ImageFormat::Png)
    } else if starts(&[0xff, 0xd8, 0xff]) {
        Some(ImageFormat::Jpeg)
    } else if starts(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(ImageFormat::Webp)
    } else if starts(b"BM") {
        Some(ImageFormat::Bmp)
    } else if starts(&[0, 0, 1, 0]) {
        Some(ImageFormat::Ico)
    } else if starts(b"II*\0") || starts(b"MM\0*") {
        Some(ImageFormat::Tiff)
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
        head.contains("<svg").then_some(ImageFormat::Svg)
    }
}

/// Downloads a remote image (`docs/design/quality.md#network-privacy`:
/// remote images in documents are loaded directly).
fn fetch(url: &str) -> Result<Arc<Image>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent("Sumi")
        .max_redirects(10)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_REMOTE_IMAGE)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    let format = sniff_image(&bytes).ok_or_else(|| "unsupported image format".to_owned())?;
    Ok(Arc::new(Image::from_bytes(format, bytes)))
}

/// The derived sources of one document revision, in document order.
#[derive(Debug, Default)]
pub struct Sources {
    /// Every formula, for numbering and macros.
    pub math: Vec<MathSource>,
    /// Inline formulas: `(leaf key, raw start)` → node.
    pub inline_math: Vec<((u64, usize), NodeId)>,
    /// Diagram fences.
    pub diagrams: Vec<(NodeId, DiagramLanguage, String)>,
    /// Code with a highlighting mode (fences, front matter, and the sources
    /// of math and HTML blocks).
    pub code: Vec<(NodeId, &'static Language, String)>,
    /// HTML blocks.
    pub html: Vec<(NodeId, String)>,
    /// Image references in Markdown and inline HTML, as written.
    pub images: Vec<String>,
    /// Front matter text.
    pub front_matter: Option<String>,
    /// Source range of each node (for the edited-block priority).
    pub ranges: HashMap<NodeId, Range<usize>>,
}

/// Node identity of the `ordinal`-th inline formula of leaf `leaf`.
#[must_use]
pub fn inline_math_node(leaf: u64, ordinal: usize) -> NodeId {
    NodeId(INLINE_MATH | (leaf << 12) | (ordinal as u64 & 0xfff))
}

fn lines_text(doc: &Document, lines: &[Range<usize>]) -> String {
    let text = doc.indexed();
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(text.slice(l.clone()));
    }
    out
}

/// Collects the derived sources of a document.
#[must_use]
pub fn collect(doc: &Document, fence: FenceOptions) -> Sources {
    let tree = doc.tree();
    let text = doc.text();
    let index = ScalarIndex::new(text);
    let opts = &doc.settings().parse;
    let lang = |name: &str| sumi_render::code::find_language(name);
    let mut s = Sources::default();
    for idx in 0..tree.blocks().len() {
        let block = tree.block(idx);
        let node = block.id;
        s.ranges.insert(node, block.range.clone());
        match &block.kind {
            BlockKind::CodeFence { .. } => {
                let info = doc.indexed().slice(block.aux.clone()).trim().to_owned();
                let code = lines_text(doc, &block.lines);
                match classify_fence(&info, fence) {
                    FenceKind::Diagram(_) => {
                        if let Some(l) = DiagramLanguage::from_fence_info(&info) {
                            s.diagrams.push((node, l, code));
                        }
                    }
                    FenceKind::Math => s.math.push(MathSource {
                        node,
                        tex: code,
                        display: true,
                    }),
                    FenceKind::Code(Some(l)) => s.code.push((node, l, code)),
                    FenceKind::Code(None) => {}
                }
            }
            BlockKind::MathBlock { .. } => {
                let tex = lines_text(doc, &block.lines);
                if let Some(l) = lang("latex") {
                    s.code.push((node, l, tex.clone()));
                }
                s.math.push(MathSource {
                    node,
                    tex,
                    display: true,
                });
            }
            BlockKind::HtmlBlock => {
                let html = lines_text(doc, &block.lines);
                if let Some(l) = lang("html") {
                    s.code.push((node, l, html.clone()));
                }
                s.html.push((node, html));
            }
            BlockKind::FrontMatter => {
                let yaml = lines_text(doc, &block.lines);
                if let Some(l) = lang("yaml") {
                    s.code.push((node, l, yaml.clone()));
                }
                s.front_matter = Some(yaml);
            }
            kind if kind.has_inline_content() => {
                let tokens = block_inlines(tree, idx, text, &index, opts);
                let mut ordinal = 0;
                inline_sources(doc, node.0, &tokens, &mut ordinal, &mut s);
            }
            _ => {}
        }
    }
    s
}

fn inline_sources(
    doc: &Document,
    leaf: u64,
    tokens: &[InlineToken],
    ordinal: &mut usize,
    s: &mut Sources,
) {
    for t in tokens {
        match &t.kind {
            InlineKind::InlineMath { .. } => {
                let node = inline_math_node(leaf, *ordinal);
                *ordinal += 1;
                s.inline_math.push(((leaf, t.raw.start), node));
                s.math.push(MathSource {
                    node,
                    tex: doc.indexed().slice(t.content.clone()).to_owned(),
                    display: false,
                });
            }
            InlineKind::Image { dest, .. } => s.images.push(dest.clone()),
            InlineKind::InlineHtml => {
                if let HtmlTag::Image(crate::projection::InlineObject::Image { src, .. }) =
                    classify_tag(doc.indexed().slice(t.raw.clone()))
                {
                    s.images.push(src);
                }
            }
            _ => {}
        }
        inline_sources(doc, leaf, &t.children, ordinal, s);
    }
}

/// Image sources of an HTML fragment (`<img src>`).
fn html_images(nodes: &[HtmlNode], out: &mut Vec<String>) {
    for n in nodes {
        if let HtmlNode::Element(e) = n {
            if e.tag == Tag::Img
                && let Some(src) = e.attr("src")
            {
                out.push(src.to_owned());
            }
            html_images(&e.children, out);
        }
    }
}

/// What image references are resolved against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolveBase {
    /// The document file.
    pub document_path: Option<PathBuf>,
    /// The front matter image root key.
    pub image_root: Option<String>,
}

impl ResolveBase {
    /// Resolves an image reference.
    #[must_use]
    pub fn resolve(&self, reference: &str) -> Resolved {
        resolve_image(
            reference,
            &ResolveContext {
                document_path: self.document_path.as_deref(),
                image_root: self.image_root.as_deref(),
                container_root: None,
            },
        )
    }
}

#[derive(Debug)]
struct Slot {
    wanted: TaskIdentity,
    preview: PreviewSlot<Presentation>,
    /// Lookup digest for code highlight results.
    lookup: Option<u64>,
    /// URL of a remote image download.
    url: Option<String>,
    cancel: Option<DiagramCancel>,
}

/// Counters for tests and diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DerivedStats {
    /// Results committed into the view (ready or error).
    pub committed: u64,
    /// Results rejected as stale or cancelled.
    pub dropped: u64,
    /// Results taken from the presentation cache without a task.
    pub cache_hits: u64,
}

#[derive(Debug, Clone, PartialEq)]
struct SyncKey {
    revision: u64,
    epoch: u64,
    settings: RenderSettings,
    theme: ThemeRevision,
    path: Option<PathBuf>,
}

/// Per-editor derived-rendering state.
pub struct DerivedStore {
    document: DocumentId,
    epoch: Epoch,
    settings: RenderSettings,
    env: RenderEnv,
    theme: ThemeRevision,
    scheduler: Scheduler<Job>,
    cache: PresentationCache<Presentation>,
    slots: HashMap<(NodeId, RendererKind), Slot>,
    inflight: HashMap<TaskId, CacheKey>,
    inline_math: HashMap<(u64, usize), NodeId>,
    html: HashMap<NodeId, (u64, Arc<HtmlFragment>)>,
    base: ResolveBase,
    remote: RemoteImages,
    code_styles: CodeStyles,
    synced: Option<SyncKey>,
    generation: u64,
    stats: DerivedStats,
}

impl std::fmt::Debug for DerivedStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DerivedStore")
            .field("document", &self.document)
            .field("slots", &self.slots.len())
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl DerivedStore {
    /// An empty store for `document`.
    pub(crate) fn new(document: DocumentId, env: RenderEnv) -> Self {
        let theme = env.revision();
        Self {
            document,
            epoch: Epoch(0),
            settings: RenderSettings::default(),
            env,
            theme,
            scheduler: Scheduler::default(),
            cache: PresentationCache::new(PRESENTATION_CACHE_BUDGET),
            slots: HashMap::new(),
            inflight: HashMap::new(),
            inline_math: HashMap::new(),
            html: HashMap::new(),
            base: ResolveBase::default(),
            remote: RemoteImages::default(),
            code_styles: CodeStyles::default(),
            synced: None,
            generation: 0,
            stats: DerivedStats::default(),
        }
    }

    /// Changes the rendering settings (takes effect at the next sync).
    pub(crate) fn set_settings(&mut self, settings: RenderSettings) {
        self.settings = settings;
    }

    /// Current settings.
    pub(crate) fn settings(&self) -> RenderSettings {
        self.settings
    }

    /// Changes the theme inputs; results of the old theme revision are
    /// discarded when they finish (`docs/design/rendering.md#committing-asynchronous-results`).
    pub(crate) fn set_env(&mut self, env: RenderEnv) {
        if env != self.env {
            self.theme = env.revision();
            self.env = env;
        }
    }

    /// Bumps whenever what the view shows changed.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Counters.
    pub(crate) fn stats(&self) -> DerivedStats {
        self.stats
    }

    /// Shared remote image table.
    pub(crate) fn remote_images(&self) -> RemoteImages {
        self.remote.clone()
    }

    /// Shared code highlight table.
    pub(crate) fn code_styles(&self) -> CodeStyles {
        self.code_styles.clone()
    }

    /// Drops all math results; the next [`Self::sync`] renders them again
    /// while the previous output stays visible.
    pub(crate) fn refresh_math(&mut self) {
        self.cache
            .invalidate_where(|k| k.kind == RendererKind::Math);
        let document = self.document;
        self.scheduler
            .cancel_where(|i| i.document == document && i.kind == RendererKind::Math);
        for ((_, kind), slot) in &mut self.slots {
            if *kind == RendererKind::Math {
                slot.wanted.node_revision = NodeRevision(!slot.wanted.node_revision.0);
            }
        }
        self.synced = None;
        self.generation += 1;
    }

    /// What image references resolve against.
    pub(crate) fn base(&self) -> &ResolveBase {
        &self.base
    }

    /// Brings the task state up to the document's current revision. Returns
    /// `true` when anything was (re)scheduled or committed from the cache.
    /// `selection` marks the edited block (higher priority, debounced).
    pub(crate) fn sync(
        &mut self,
        doc: &Document,
        selection: Option<(usize, usize)>,
        now: Duration,
    ) -> bool {
        let key = SyncKey {
            revision: doc.revision(),
            epoch: doc.epoch(),
            settings: self.settings,
            theme: self.theme,
            path: doc.path().cloned(),
        };
        if self.synced.as_ref() == Some(&key) {
            return false;
        }
        if Epoch(doc.epoch()) != self.epoch {
            // Document switch / reload: every old task is void.
            self.epoch = Epoch(doc.epoch());
            self.scheduler.retire_epochs(self.document, self.epoch);
            self.slots.clear();
        }
        self.synced = Some(key);
        let before = self.generation;
        let sources = collect(doc, self.settings.fence);
        self.base = ResolveBase {
            document_path: doc.path().cloned(),
            image_root: sources
                .front_matter
                .as_deref()
                .and_then(|y| sumi_config::FileSettings::from_front_matter(y).image_root),
        };
        let edited = |node: NodeId| {
            selection.is_some_and(|(a, b)| {
                sources
                    .ranges
                    .get(&node)
                    .is_some_and(|r| a <= r.end && r.start <= b)
            })
        };
        let mut live: HashSet<(NodeId, RendererKind)> = HashSet::new();

        // Math: numbering and macros over the whole document, then one task
        // per formula whose prepared form changed.
        let plan = prepare_document(&sources.math, &self.settings.math);
        self.inline_math = sources.inline_math.iter().cloned().collect();
        let math_options = self.env.math;
        for f in plan.formulas() {
            let owner = if f.node.0 & INLINE_MATH == 0 {
                f.node
            } else {
                NodeId((f.node.0 & !INLINE_MATH) >> 12)
            };
            let active = edited(owner);
            let key = f.cache_key(&math_options, self.theme);
            live.insert((f.node, RendererKind::Math));
            self.want(
                f.node,
                RendererKind::Math,
                key,
                active,
                if active {
                    MATH_PREVIEW_DEBOUNCE
                } else {
                    Duration::ZERO
                },
                now,
                || Job::Math(Box::new(f.clone()), math_options),
            );
        }

        for (node, language, source) in &sources.diagrams {
            let active = edited(*node);
            let key = CacheKey {
                kind: RendererKind::Diagram,
                input: Arc::from(source.as_str()),
                options: digest(&format!("{language:?}|{:?}", self.env.diagram)),
                font_metrics_version: 0,
                theme_revision: self.theme,
                display_mode: DisplayMode::Block,
                numbering: None,
                image: None,
            };
            live.insert((*node, RendererKind::Diagram));
            let cancel = DiagramCancel::new();
            let job_cancel = cancel.clone();
            let options = self.env.diagram.clone();
            let scheduled = self.want(
                *node,
                RendererKind::Diagram,
                key,
                active,
                if active {
                    DIAGRAM_PREVIEW_DEBOUNCE
                } else {
                    Duration::ZERO
                },
                now,
                || Job::Diagram(*language, source.clone(), Box::new(options), job_cancel),
            );
            if scheduled && let Some(slot) = self.slots.get_mut(&(*node, RendererKind::Diagram)) {
                // A superseded render stops at its next checkpoint.
                if let Some(old) = slot.cancel.replace(cancel) {
                    old.cancel();
                }
            }
        }

        let mut styles = HashMap::new();
        for (node, language, code) in &sources.code {
            let key = CacheKey {
                kind: RendererKind::CodeHighlight,
                input: Arc::from(code.as_str()),
                options: digest(language.id),
                font_metrics_version: 0,
                theme_revision: ThemeRevision(0),
                display_mode: DisplayMode::None,
                numbering: None,
                image: None,
            };
            live.insert((*node, RendererKind::CodeHighlight));
            let active = edited(*node);
            let lang = *language;
            self.want(
                *node,
                RendererKind::CodeHighlight,
                key,
                active,
                Duration::ZERO,
                now,
                || Job::Code(lang, code.clone()),
            );
            let lookup = code_digest(language, code);
            if let Some(slot) = self.slots.get_mut(&(*node, RendererKind::CodeHighlight)) {
                slot.lookup = Some(lookup);
                // The current tokens, or the last ones while re-highlighting
                // (positions are re-validated when drawn).
                if let Some(p) = slot.preview.view(slot.wanted.node_revision).presentation {
                    styles.insert(lookup, p);
                }
            }
        }
        if let Ok(mut map) = self.code_styles.write() {
            *map = styles;
        }

        let mut html = HashMap::new();
        let mut images = sources.images.clone();
        for (node, source) in &sources.html {
            let d = digest(source.as_str());
            let fragment = match self.html.get(node) {
                Some((old, f)) if *old == d => f.clone(),
                _ => Arc::new(parse_fragment(source)),
            };
            html_images(&fragment.nodes, &mut images);
            html.insert(*node, (d, fragment));
        }
        if html != self.html {
            self.generation += 1;
        }
        self.html = html;

        let mut seen = HashSet::new();
        for reference in images {
            let Resolved::Remote(url) = self.base.resolve(&reference) else {
                continue;
            };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                continue;
            }
            if !seen.insert(url.clone()) {
                continue;
            }
            let node = NodeId(REMOTE_IMAGE | (digest(url.as_str()) >> 4));
            live.insert((node, RendererKind::ImageDecode));
            let key = CacheKey {
                kind: RendererKind::ImageDecode,
                input: Arc::from(url.as_str()),
                options: 0,
                font_metrics_version: 0,
                theme_revision: ThemeRevision(0),
                display_mode: DisplayMode::None,
                numbering: None,
                image: None,
            };
            let u = url.clone();
            self.want(
                node,
                RendererKind::ImageDecode,
                key,
                false,
                Duration::ZERO,
                now,
                || Job::Remote(u),
            );
            if let Some(slot) = self.slots.get_mut(&(node, RendererKind::ImageDecode)) {
                slot.url = Some(url.clone());
            }
            if let Ok(mut map) = self.remote.write() {
                map.entry(url).or_insert(RemoteImage::Loading);
            }
        }

        // Nodes that disappeared: cancel their work and forget their state.
        let gone: Vec<(NodeId, RendererKind)> = self
            .slots
            .keys()
            .filter(|k| !live.contains(k))
            .copied()
            .collect();
        for (node, kind) in gone {
            if let Some(slot) = self.slots.remove(&(node, kind))
                && let Some(c) = slot.cancel
            {
                c.cancel();
            }
            let document = self.document;
            self.scheduler
                .cancel_where(|i| i.document == document && i.node == node && i.kind == kind);
        }
        self.generation != before
    }

    /// Wants `key` for `(node, kind)`: commits a cached result at once, else
    /// schedules a task (superseding older versions). Returns `true` when a
    /// task was scheduled.
    #[allow(clippy::too_many_arguments)]
    fn want(
        &mut self,
        node: NodeId,
        kind: RendererKind,
        key: CacheKey,
        active: bool,
        debounce: Duration,
        now: Duration,
        job: impl FnOnce() -> Job,
    ) -> bool {
        let identity = TaskIdentity {
            document: self.document,
            epoch: self.epoch,
            node,
            node_revision: NodeRevision(digest(&key)),
            theme_revision: self.theme,
            kind,
        };
        let slot = match self.slots.entry((node, kind)) {
            std::collections::hash_map::Entry::Occupied(o) => {
                let slot = o.into_mut();
                if slot.wanted == identity {
                    // This version is already pending, running or committed.
                    return false;
                }
                slot
            }
            std::collections::hash_map::Entry::Vacant(v) => v.insert(Slot {
                wanted: identity,
                preview: PreviewSlot::new(),
                lookup: None,
                url: None,
                cancel: None,
            }),
        };
        slot.wanted = identity;
        if let Some(p) = self.cache.get(&key) {
            slot.preview.commit_ready(identity.node_revision, p);
            self.stats.cache_hits += 1;
            self.generation += 1;
            let document = self.document;
            self.scheduler
                .cancel_where(|i| i.document == document && i.node == node && i.kind == kind);
            return false;
        }
        let priority = if active {
            Priority::ActiveEdit
        } else {
            Priority::Visible
        };
        let id = self.scheduler.schedule(
            TaskRequest {
                identity,
                priority,
                debounce,
                input: job(),
            },
            now,
        );
        self.inflight.insert(id, key);
        true
    }

    /// Tasks due now, within the concurrency limits.
    pub(crate) fn dispatch(&mut self, now: Duration) -> Vec<Dispatch<Job>> {
        for t in self.scheduler.expire(now) {
            self.inflight.remove(&t.id);
            if let Some(slot) = self.slots.get_mut(&(t.identity.node, t.identity.kind))
                && slot.wanted == t.identity
            {
                slot.preview.commit_error(
                    t.identity.node_revision,
                    vec![diagnostic(
                        "render.timeout",
                        "rendering timed out".to_owned(),
                    )],
                );
                self.generation += 1;
            }
        }
        let _ = self.scheduler.take_releases();
        self.scheduler.dispatch(now)
    }

    /// When the owner must call [`Self::dispatch`] again.
    pub(crate) fn next_wakeup(&self, now: Duration) -> Option<Duration> {
        self.scheduler.next_wakeup(now)
    }

    /// Commits a finished task after re-validating its identity. Returns
    /// `true` when the view must refresh.
    pub(crate) fn complete(
        &mut self,
        id: TaskId,
        outcome: Result<TaskOutput<Presentation>, TaskFailure>,
    ) -> bool {
        let key = self.inflight.remove(&id);
        let slots = &self.slots;
        let validator =
            |i: &TaskIdentity| slots.get(&(i.node, i.kind)).is_some_and(|s| s.wanted == *i);
        let completion = self.scheduler.complete(id, outcome, &validator);
        let _ = self.scheduler.take_releases();
        let Completion::Committed(result) = completion else {
            self.stats.dropped += 1;
            return false;
        };
        let identity = result.identity;
        let Some(slot) = self.slots.get_mut(&(identity.node, identity.kind)) else {
            return false;
        };
        let rev = identity.node_revision;
        match (result.state, result.presentation, key) {
            (TaskState::Ready, Some(p), Some(key)) => {
                let p = self.cache.insert(key, p);
                if let (Some(lookup), Presentation::Code(_)) = (slot.lookup, &*p)
                    && let Ok(mut map) = self.code_styles.write()
                {
                    map.insert(lookup, p.clone());
                }
                if let (Some(url), Presentation::Image(image)) = (&slot.url, &*p)
                    && let Ok(mut map) = self.remote.write()
                {
                    map.insert(url.clone(), RemoteImage::Ready(image.clone()));
                }
                slot.preview.commit_ready(rev, p);
            }
            (_, _, _) => {
                if let Some(url) = &slot.url
                    && let Ok(mut map) = self.remote.write()
                {
                    map.insert(url.clone(), RemoteImage::Failed);
                }
                slot.preview.commit_error(rev, result.diagnostics);
            }
        }
        self.stats.committed += 1;
        self.generation += 1;
        true
    }

    /// What a block node shows for `kind`.
    pub(crate) fn shown(&self, node: NodeId, kind: RendererKind) -> Shown {
        let Some(slot) = self.slots.get(&(node, kind)) else {
            return Shown {
                pending: true,
                ..Shown::default()
            };
        };
        let view = slot.preview.view(slot.wanted.node_revision);
        let has_error = !view.diagnostics.is_empty();
        Shown {
            pending: !has_error && (view.presentation.is_none() || view.not_updated),
            not_updated: has_error && view.not_updated,
            presentation: view.presentation,
            diagnostics: view.diagnostics,
        }
    }

    /// What the inline formula at `raw_start` in leaf `leaf` shows.
    pub(crate) fn inline_math(&self, leaf: u64, raw_start: usize) -> Option<Shown> {
        let node = self.inline_math.get(&(leaf, raw_start))?;
        Some(self.shown(*node, RendererKind::Math))
    }

    /// The sanitized tree of an HTML block.
    pub(crate) fn html(&self, node: NodeId) -> Option<Arc<HtmlFragment>> {
        self.html.get(&node).map(|(_, f)| f.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use sumi_document::EditSettings;
    use sumi_text::FileFormat;

    fn doc(text: &str) -> Document {
        let mut settings = EditSettings::default();
        settings.parse.inline_math = true;
        Document::new(DocumentId(1), text, FileFormat::default(), settings)
    }

    fn env() -> RenderEnv {
        RenderEnv {
            math: MathRenderOptions::default(),
            diagram: DiagramOptions::default(),
        }
    }

    fn drain(store: &mut DerivedStore, now: Duration) -> usize {
        let mut n = 0;
        loop {
            let jobs = store.dispatch(now);
            if jobs.is_empty() {
                return n;
            }
            for d in jobs {
                let out = run(d.input, &d.token);
                store.complete(d.id, out);
                n += 1;
            }
        }
    }

    #[test]
    fn collects_sources_in_document_order() {
        let d = doc(
            "a $x$ ![i](https://e.com/a.png)\n\n$$\ny\n$$\n\n```mermaid\ngraph TD\nA-->B\n```\n\n```rust\nfn x() {}\n```\n\n<div>h</div>\n",
        );
        let off = collect(&d, FenceOptions::default());
        assert_eq!(off.math.len(), 2);
        assert!(off.diagrams.is_empty(), "diagrams are off by default");
        let on = collect(
            &d,
            FenceOptions {
                diagrams: true,
                code_math: false,
            },
        );
        assert_eq!(on.diagrams.len(), 1);
        assert_eq!(on.diagrams[0].2, "graph TD\nA-->B");
        assert_eq!(on.math[1].tex, "y");
        assert!(!on.math[0].display && on.math[1].display);
        assert_eq!(on.images, ["https://e.com/a.png"]);
        assert_eq!(on.html.len(), 1);
        assert!(
            on.code
                .iter()
                .any(|(_, l, c)| l.id == "rust" && c == "fn x() {}")
        );
    }

    #[test]
    fn renders_through_the_scheduler_and_caches() {
        let d = doc("$$\nx^2\n$$\n");
        let mut s = DerivedStore::new(d.id(), env());
        assert!(!s.sync(&d, None, Duration::ZERO));
        let node = d.tree().block(d.tree().roots()[0]).id;
        assert!(s.shown(node, RendererKind::Math).pending);
        assert!(drain(&mut s, Duration::ZERO) >= 1);
        let shown = s.shown(node, RendererKind::Math);
        assert!(!shown.pending);
        assert!(matches!(
            shown.presentation.as_deref(),
            Some(Presentation::Math(_))
        ));
        // Same input in a new store generation: served from the cache.
        s.synced = None;
        s.slots.clear();
        s.sync(&d, None, Duration::ZERO);
        assert!(s.stats().cache_hits >= 1);
    }

    #[test]
    fn stale_results_are_dropped_after_an_edit() {
        let mut d = doc("$$\na\n$$\n");
        let mut s = DerivedStore::new(d.id(), env());
        s.sync(&d, None, Duration::ZERO);
        let old = s.dispatch(Duration::ZERO);
        assert!(!old.is_empty());
        // Edit the formula while the old task runs.
        let req = sumi_document::EditRequest {
            base_revision: d.revision(),
            edits: vec![sumi_document::TextEdit::new(3..4, "b".to_owned())],
            selection_after: sumi_document::Selection::caret(4),
            origin: sumi_document::Origin::Command,
            merge: None,
            replaces_document: false,
        };
        d.apply(req, 0).expect("edit");
        s.sync(&d, None, Duration::ZERO);
        for job in old {
            let out = run(job.input, &job.token);
            assert!(!s.complete(job.id, out), "the old revision never commits");
        }
        assert!(s.stats().dropped >= 1);
        drain(&mut s, Duration::ZERO);
        let node = d.tree().block(d.tree().roots()[0]).id;
        let shown = s.shown(node, RendererKind::Math);
        let Some(Presentation::Math(m)) = shown.presentation.as_deref() else {
            panic!("math")
        };
        assert_eq!(m.render.spoken, sumi_render::math::spoken_text("b"));
    }

    #[test]
    fn errors_keep_the_source_and_mark_old_results() {
        let mut d = doc("$$\na\n$$\n");
        let mut s = DerivedStore::new(d.id(), env());
        s.sync(&d, None, Duration::ZERO);
        drain(&mut s, Duration::ZERO);
        let req = sumi_document::EditRequest {
            base_revision: d.revision(),
            edits: vec![sumi_document::TextEdit::new(3..4, "\\frac{".to_owned())],
            selection_after: sumi_document::Selection::caret(4),
            origin: sumi_document::Origin::Command,
            merge: None,
            replaces_document: false,
        };
        d.apply(req, 0).expect("edit");
        s.sync(&d, None, Duration::ZERO);
        drain(&mut s, Duration::ZERO);
        let node = d.tree().block(d.tree().roots()[0]).id;
        let shown = s.shown(node, RendererKind::Math);
        assert!(shown.not_updated, "old preview flagged");
        assert!(!shown.diagnostics.is_empty());
        assert!(shown.presentation.is_some());
    }

    #[test]
    fn sniffs_image_formats() {
        assert_eq!(sniff_image(b"\x89PNG\r\n"), Some(ImageFormat::Png));
        assert_eq!(sniff_image(b"<?xml?><svg/>"), Some(ImageFormat::Svg));
        assert_eq!(sniff_image(b"hello"), None);
    }
}
