//! HTML safe subset (`docs/design/rendering.md#html-content-embeds-media`).
//!
//! Raw HTML stays document text; [`parse_fragment`] derives a sanitized
//! element tree from it that contains only the
//! [allowed tags and attributes](../../../../docs/design/rendering.md#allowed-tags-attributes).
//! There is no script environment: event handlers, scripts and unsafe URLs
//! never reach the tree. Per [A6](../../../../docs/architecture.md#a6),
//! `iframe`, `video` and `audio` become [`Embed`] placeholder data (source,
//! origin, title, poster, known size) that the UI shows as a card with an
//! "Open externally" action; nothing is loaded or played.
//!
//! Forbidden tags do not silently disappear
//! (`docs/design/document.md#html-syntax`): they become [`HtmlNode::Blocked`]
//! carrying their markup as visible text, plus an [`HtmlDiagnostic`].

mod sanitize;
mod sink;

pub use sanitize::parse_fragment;

/// The sanitized result of one HTML block or inline HTML run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HtmlFragment {
    /// Top-level nodes.
    pub nodes: Vec<HtmlNode>,
    /// Everything that was removed or blocked, in document order.
    pub diagnostics: Vec<HtmlDiagnostic>,
}

impl HtmlFragment {
    /// Whether the fragment only contains text and phrasing elements
    /// (`u`, `kbd`, `span`, `br`, `img`, `a`, …), so it can be drawn directly
    /// in the body line instead of a separate isolated preview area
    /// (`docs/design/rendering.md#safe-preview-model`).
    #[must_use]
    pub fn is_inline(&self) -> bool {
        fn inline(node: &HtmlNode) -> bool {
            match node {
                HtmlNode::Text(_) => true,
                HtmlNode::Element(e) => e.tag.is_inline() && e.children.iter().all(inline),
                HtmlNode::Embed(_) | HtmlNode::Blocked(_) => false,
            }
        }
        self.nodes.iter().all(inline)
    }
}

/// A node of the sanitized tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlNode {
    /// Text (entities already decoded).
    Text(String),
    /// An allowed element.
    Element(HtmlElement),
    /// An `iframe` / `video` / `audio` placeholder ([A6](../../../../docs/architecture.md#a6)).
    Embed(Embed),
    /// A forbidden element shown as raw markup text.
    Blocked(Blocked),
}

/// An allowed element with only allowed attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlElement {
    /// Tag.
    pub tag: Tag,
    /// Allowed attributes except `style`, in source order; names lowercase.
    pub attrs: Vec<(String, String)>,
    /// Parsed and filtered `style` declarations, confined to this block.
    pub style: Vec<StyleDeclaration>,
    /// Children.
    pub children: Vec<HtmlNode>,
}

impl HtmlElement {
    /// The value of an attribute.
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The value of a style property (last declaration wins).
    #[must_use]
    pub fn style(&self, property: &str) -> Option<&str> {
        self.style
            .iter()
            .rev()
            .find(|d| d.property == property)
            .map(|d| d.value.as_str())
    }

    /// The image zoom written by "Zoom Image" (`style="zoom:X%"`), in percent
    /// (`docs/design/rendering.md#image-operations`).
    #[must_use]
    pub fn zoom_percent(&self) -> Option<f32> {
        crate::image::parse_zoom(self.style("zoom")?)
    }
}

/// One `property: value` pair of an inline `style` attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleDeclaration {
    /// Lowercase property name.
    pub property: String,
    /// Trimmed value.
    pub value: String,
}

/// A forbidden element, rendered as its markup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// Lowercase tag name.
    pub tag: String,
    /// The element re-serialized as HTML source text, to be shown verbatim
    /// (never interpreted).
    pub markup: String,
}

/// Kind of embedded content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedKind {
    /// `<iframe>`.
    Iframe,
    /// `<video>`.
    Video,
    /// `<audio>`.
    Audio,
}

/// One `<source>` of a media element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSource {
    /// Sanitized `src`, as written.
    pub src: String,
}

/// Placeholder data for an `iframe` / `video` / `audio`
/// (`docs/design/rendering.md#iframe-embeds`, `#media`).
///
/// The card's size is decided by Sumi from this data alone; no message from
/// embedded content can change it (R10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Embed {
    /// Kind.
    pub kind: EmbedKind,
    /// Effective source: `src`, else the first `<source>`; sanitized, as
    /// written (relative paths are resolved with
    /// [`resolve_media`](crate::image::resolve_media)).
    pub src: Option<String>,
    /// Origin shown on the card (`https://host` or the local path).
    pub origin: Option<String>,
    /// `title` attribute.
    pub title: Option<String>,
    /// Video `poster`, sanitized.
    pub poster: Option<String>,
    /// Width in CSS pixels, when given as a number.
    pub width: Option<u32>,
    /// Height in CSS pixels, when given as a number.
    pub height: Option<u32>,
    /// All `<source>` children.
    pub sources: Vec<MediaSource>,
    /// `src` of all `<track>` children.
    pub tracks: Vec<String>,
}

impl Embed {
    /// Known aspect ratio `(width, height)`; `None` when unknown.
    #[must_use]
    pub fn aspect_ratio(&self) -> Option<(u32, u32)> {
        match (self.width, self.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
            _ => None,
        }
    }
}

/// What the sanitizer removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HtmlDiagnosticKind {
    /// A tag outside the allowlist, shown as raw markup.
    ForbiddenTag,
    /// An `on*` event handler attribute.
    EventHandler,
    /// An attribute outside the allowlist for its tag.
    UnsupportedAttribute,
    /// A URL with a disallowed scheme (`javascript:`, …).
    UnsafeUrl,
    /// A style declaration that could load resources or run code.
    UnsafeStyle,
}

impl HtmlDiagnosticKind {
    /// Stable code, also the localization message key suffix.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::ForbiddenTag => "html.forbidden-tag",
            Self::EventHandler => "html.event-handler",
            Self::UnsupportedAttribute => "html.unsupported-attribute",
            Self::UnsafeUrl => "html.unsafe-url",
            Self::UnsafeStyle => "html.unsafe-style",
        }
    }

    /// Whether this is a security finding (as opposed to an unsupported but
    /// harmless attribute).
    #[must_use]
    pub fn is_security(self) -> bool {
        !matches!(self, Self::UnsupportedAttribute)
    }
}

/// A sanitizer finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlDiagnostic {
    /// Kind.
    pub kind: HtmlDiagnosticKind,
    /// Lowercase tag name.
    pub tag: String,
    /// Attribute (or style property) concerned, if any.
    pub attribute: Option<String>,
}

macro_rules! tags {
    ($($variant:ident = $name:literal, $inline:literal;)*) => {
        /// The allowed tags (`docs/design/rendering.md#allowed-tags-attributes`),
        /// except `iframe`, `video` and `audio`, which become [`Embed`]s.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Tag {
            $(
                #[doc = concat!("`<", $name, ">`")]
                $variant,
            )*
        }

        impl Tag {
            /// Looks up an allowed tag by lowercase name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// Lowercase tag name.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// Whether the element is phrasing (inline) content.
            #[must_use]
            pub fn is_inline(self) -> bool {
                match self {
                    $(Self::$variant => $inline,)*
                }
            }
        }
    };
}

tags! {
    P = "p", false;
    Div = "div", false;
    Span = "span", true;
    Br = "br", true;
    Hr = "hr", false;
    H1 = "h1", false;
    H2 = "h2", false;
    H3 = "h3", false;
    H4 = "h4", false;
    H5 = "h5", false;
    H6 = "h6", false;
    Blockquote = "blockquote", false;
    Pre = "pre", false;
    Code = "code", true;
    Em = "em", true;
    Strong = "strong", true;
    B = "b", true;
    I = "i", true;
    Del = "del", true;
    S = "s", true;
    U = "u", true;
    Sup = "sup", true;
    Sub = "sub", true;
    Mark = "mark", true;
    Kbd = "kbd", true;
    Samp = "samp", true;
    Small = "small", true;
    Ul = "ul", false;
    Ol = "ol", false;
    Li = "li", false;
    Dl = "dl", false;
    Dt = "dt", false;
    Dd = "dd", false;
    Table = "table", false;
    Thead = "thead", false;
    Tbody = "tbody", false;
    Tfoot = "tfoot", false;
    Tr = "tr", false;
    Th = "th", false;
    Td = "td", false;
    Caption = "caption", false;
    Figure = "figure", false;
    Figcaption = "figcaption", false;
    A = "a", true;
    Img = "img", true;
    Source = "source", false;
    Track = "track", false;
    Details = "details", false;
    Summary = "summary", false;
}
