//! Export profiles and global export options
//! (`docs/design/export.md#formats-export-profiles`, `#profile-fields`).
//!
//! The whole model is stored verbatim in the `export` group of the
//! Preferences (`sumi_config::Preferences::export`) and normalized on read:
//! [`ExportSettings::from_value`] repairs out-of-range values and always
//! restores the four built-in profiles.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Fixed ids of the built-in profiles.
pub const BUILTIN_IDS: [&str; 4] = ["pdf", "html", "html-plain", "image"];

/// Default PDF margin in millimetres.
pub const DEFAULT_MARGIN_MM: f32 = 16.0;
/// Default image width in px.
pub const DEFAULT_IMAGE_WIDTH: u32 = 640;
/// Default image font size in px.
pub const DEFAULT_IMAGE_FONT_SIZE: f32 = 24.0;
/// Default Epub chapter level.
pub const DEFAULT_EPUB_CHAPTER_LEVEL: u8 = 3;
/// Default hard-wrap column for Markdown dialect export.
pub const DEFAULT_WRAP_COLUMNS: u16 = 130;
/// Image width bounds in px.
pub const IMAGE_WIDTH_RANGE: std::ops::RangeInclusive<u32> = 100..=8000;
/// Image font size bounds in px.
pub const IMAGE_FONT_SIZE_RANGE: std::ops::RangeInclusive<f32> = 6.0..=96.0;
/// Custom paper side bounds in millimetres.
pub const PAPER_SIDE_RANGE_MM: std::ops::RangeInclusive<f32> = 30.0..=2000.0;

/// Where "Export" proposes to put the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", tag = "mode", content = "path")]
pub enum DefaultDir {
    /// Same as the source when it has one, else the last export folder.
    #[default]
    Automatic,
    /// Always the source file's folder.
    SameAsSource,
    /// A fixed folder.
    Custom(PathBuf),
}

/// Global export options plus the profile list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportSettings {
    /// Default directory for exported files.
    pub default_dir: DefaultDir,
    /// Pandoc executable; `None` = auto-detect on `PATH`.
    pub pandoc_path: Option<PathBuf>,
    /// Open the file location after export (off by default).
    pub open_location_after_export: bool,
    /// Read and override export settings from YAML front matter (off by
    /// default).
    pub read_yaml_overrides: bool,
    /// Built-in profiles followed by the user list, in menu order.
    pub profiles: Vec<ExportProfile>,
    /// The last successful export, for "Export with Previous Settings".
    pub last_export: Option<LastExport>,
}

impl Default for ExportSettings {
    fn default() -> Self {
        let mut profiles = builtin_profiles();
        profiles.extend(default_user_profiles());
        Self {
            default_dir: DefaultDir::Automatic,
            pandoc_path: None,
            open_location_after_export: false,
            read_yaml_overrides: false,
            profiles,
            last_export: None,
        }
    }
}

/// A remembered export ("Export with Previous Settings", X08).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastExport {
    /// Profile id.
    pub profile: String,
    /// Target written.
    pub target: PathBuf,
    /// Source document, if it had a path.
    pub source: Option<PathBuf>,
}

/// One entry of the "File → Export" menu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProfile {
    /// Stable id (built-ins use [`BUILTIN_IDS`]).
    pub id: String,
    /// Display name (built-ins are localized by id, this is the fallback).
    pub name: String,
    /// Format and its fields.
    pub format: ProfileFormat,
    /// After-export actions.
    #[serde(default)]
    pub after: AfterExport,
}

impl ExportProfile {
    /// Whether this is a built-in profile (cannot be deleted, renamed or moved).
    #[must_use]
    pub fn is_builtin(&self) -> bool {
        BUILTIN_IDS.contains(&self.id.as_str())
    }

    /// File extension of the output (without the dot), `None` for custom
    /// commands without a file target.
    #[must_use]
    pub fn extension(&self) -> Option<String> {
        match &self.format {
            ProfileFormat::Pdf(_) => Some("pdf".into()),
            ProfileFormat::Html(_) | ProfileFormat::HtmlPlain(_) => Some("html".into()),
            ProfileFormat::Image(_) => Some("png".into()),
            ProfileFormat::Pandoc(p) => Some(p.target.extension()),
            ProfileFormat::Custom(c) => match c.dialog {
                SaveDialog::File => Some(c.extension.trim_start_matches('.').to_owned()),
                SaveDialog::None | SaveDialog::Folder => None,
            },
        }
    }

    /// Whether the export needs Pandoc.
    #[must_use]
    pub fn needs_pandoc(&self) -> bool {
        matches!(self.format, ProfileFormat::Pandoc(_))
    }
}

/// After-export actions of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AfterExport {
    /// Open the file location; `None` inherits the global option.
    pub open_location: Option<bool>,
    /// Open the exported file.
    pub open_file: bool,
    /// Shell command run after a successful export (empty = none); may use
    /// `${outputPath}` and the other [command variables](crate::command).
    pub run_command: String,
    /// Show the command output.
    pub show_command_output: bool,
}

impl AfterExport {
    /// Effective "open location" given the global option.
    #[must_use]
    pub fn open_location(&self, global: bool) -> bool {
        self.open_location.unwrap_or(global)
    }
}

/// Format-specific fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum ProfileFormat {
    /// Built-in PDF.
    Pdf(PdfOptions),
    /// Built-in themed HTML.
    Html(HtmlOptions),
    /// Built-in HTML without styles.
    HtmlPlain(HtmlPlainOptions),
    /// Built-in image.
    Image(ImageOptions),
    /// A Pandoc target.
    Pandoc(PandocOptions),
    /// A custom command.
    Custom(CustomOptions),
}

/// Paper size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Paper {
    /// 148 × 210 mm.
    A5,
    /// 210 × 297 mm.
    #[default]
    A4,
    /// 297 × 420 mm.
    A3,
    /// 8.5 × 11 in.
    Letter,
    /// 8.5 × 14 in.
    Legal,
    /// 11 × 17 in.
    Tabloid,
    /// Custom width × height in mm.
    Custom {
        /// Width in mm.
        width: f32,
        /// Height in mm.
        height: f32,
    },
}

impl Paper {
    /// Size in millimetres (width, height).
    #[must_use]
    pub fn size_mm(self) -> (f32, f32) {
        match self {
            Self::A5 => (148.0, 210.0),
            Self::A4 => (210.0, 297.0),
            Self::A3 => (297.0, 420.0),
            Self::Letter => (215.9, 279.4),
            Self::Legal => (215.9, 355.6),
            Self::Tabloid => (279.4, 431.8),
            Self::Custom { width, height } => (width, height),
        }
    }

    /// Parses a YAML / settings value: a paper name (`A4`, `US Letter`,
    /// `letter`, …) or `<w>x<h>` in millimetres (`210x297`, `210mm x 297mm`).
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let v = value.trim().to_ascii_lowercase();
        let v = v.strip_prefix("us ").unwrap_or(&v);
        Some(match v {
            "a5" => Self::A5,
            "a4" => Self::A4,
            "a3" => Self::A3,
            "letter" => Self::Letter,
            "legal" => Self::Legal,
            "tabloid" => Self::Tabloid,
            _ => {
                let (w, h) = v.split_once(['x', '×', '*'])?;
                let p = Self::Custom {
                    width: parse_mm(w)?,
                    height: parse_mm(h)?,
                };
                return p.valid().then_some(p);
            }
        })
    }

    fn valid(self) -> bool {
        let (w, h) = self.size_mm();
        PAPER_SIDE_RANGE_MM.contains(&w) && PAPER_SIDE_RANGE_MM.contains(&h)
    }
}

/// Parses a length in millimetres: `16`, `16mm`, `16 mm`.
fn parse_mm(s: &str) -> Option<f32> {
    let s = s.trim();
    let s = s.strip_suffix("mm").unwrap_or(s).trim();
    let v: f32 = s.parse().ok()?;
    v.is_finite().then_some(v)
}

/// Page margins.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Margins {
    /// 16 mm on every side.
    #[default]
    Default,
    /// Custom margins in mm.
    Custom {
        /// Top.
        top: f32,
        /// Bottom.
        bottom: f32,
        /// Left.
        left: f32,
        /// Right.
        right: f32,
    },
}

impl Margins {
    /// (top, bottom, left, right) in mm.
    #[must_use]
    pub fn mm(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Default => (
                DEFAULT_MARGIN_MM,
                DEFAULT_MARGIN_MM,
                DEFAULT_MARGIN_MM,
                DEFAULT_MARGIN_MM,
            ),
            Self::Custom {
                top,
                bottom,
                left,
                right,
            } => (top, bottom, left, right),
        }
    }
}

/// PDF profile fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PdfOptions {
    /// Paper.
    pub paper: Paper,
    /// Margins.
    pub margins: Margins,
    /// Export theme id; `None` = the current theme.
    pub theme: Option<String>,
    /// Page break before every highest-level heading.
    pub page_break_top_level: bool,
    /// Header template (empty by default).
    pub header: String,
    /// Footer template (empty by default).
    pub footer: String,
    /// Author (used when the file metadata has none).
    pub author: String,
    /// Extra HTML appended to the body.
    pub append_html: String,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            paper: Paper::A4,
            margins: Margins::Default,
            theme: None,
            page_break_top_level: false,
            header: String::new(),
            footer: String::new(),
            author: String::new(),
            append_html: String::new(),
        }
    }
}

impl PdfOptions {
    /// Applies `P-export-*` front-matter fields (only when the global
    /// "read YAML" option is on; the caller checks it). Only presentation
    /// fields can be overridden; unknown keys and invalid values are ignored.
    pub fn apply_yaml(&mut self, fields: &[(String, String)]) {
        let mut m = self.margins.mm();
        let mut margins_set = false;
        for (k, v) in fields {
            match k.as_str() {
                "paper" => {
                    if let Some(p) = Paper::parse(v) {
                        self.paper = p;
                    }
                }
                "margin" => {
                    if let Some(x) = parse_mm(v).filter(|x| *x >= 0.0) {
                        m = (x, x, x, x);
                        margins_set = true;
                    }
                }
                "margin-top" | "margin-bottom" | "margin-left" | "margin-right" => {
                    if let Some(x) = parse_mm(v).filter(|x| *x >= 0.0) {
                        match k.as_str() {
                            "margin-top" => m.0 = x,
                            "margin-bottom" => m.1 = x,
                            "margin-left" => m.2 = x,
                            _ => m.3 = x,
                        }
                        margins_set = true;
                    }
                }
                "header" => self.header.clone_from(v),
                "footer" => self.footer.clone_from(v),
                "append-body" => self.append_html.clone_from(v),
                _ => {}
            }
        }
        if margins_set {
            self.margins = Margins::Custom {
                top: m.0,
                bottom: m.1,
                left: m.2,
                right: m.3,
            };
        }
    }
}

/// Themed HTML profile fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HtmlOptions {
    /// Include the outline sidebar.
    pub outline_sidebar: bool,
    /// Export theme id; `None` = the current theme.
    pub theme: Option<String>,
    /// Appended verbatim to `<head>`.
    pub append_head: String,
    /// Appended verbatim to `<body>`.
    pub append_body: String,
}

/// HTML-without-styles profile fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HtmlPlainOptions {
    /// Appended verbatim to `<head>`.
    pub append_head: String,
    /// Appended verbatim to `<body>`.
    pub append_body: String,
}

fn apply_yaml_head_body(head: &mut String, body: &mut String, fields: &[(String, String)]) {
    for (k, v) in fields {
        match k.as_str() {
            "append-head" => head.clone_from(v),
            "append-body" => body.clone_from(v),
            _ => {}
        }
    }
}

impl HtmlOptions {
    /// Applies `P-export-append-head` / `-append-body` front-matter fields.
    pub fn apply_yaml(&mut self, fields: &[(String, String)]) {
        apply_yaml_head_body(&mut self.append_head, &mut self.append_body, fields);
    }
}

impl HtmlPlainOptions {
    /// Applies `P-export-append-head` / `-append-body` front-matter fields.
    pub fn apply_yaml(&mut self, fields: &[(String, String)]) {
        apply_yaml_head_body(&mut self.append_head, &mut self.append_body, fields);
    }
}

/// Image quality: controls the pixel ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ImageQuality {
    /// 1× (the configured width is the pixel width).
    #[default]
    Automatic,
    /// 1.5×.
    Medium,
    /// 2×.
    High,
    /// 3×.
    Best,
}

impl ImageQuality {
    /// Device pixels per CSS px.
    #[must_use]
    pub fn pixel_ratio(self) -> f32 {
        match self {
            Self::Automatic => 1.0,
            Self::Medium => 1.5,
            Self::High => 2.0,
            Self::Best => 3.0,
        }
    }
}

/// Image font size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "px")]
pub enum ImageFontSize {
    /// A fixed size in px (24 by default).
    Custom(f32),
    /// The export theme's body font size.
    Theme,
}

impl Default for ImageFontSize {
    fn default() -> Self {
        Self::Custom(DEFAULT_IMAGE_FONT_SIZE)
    }
}

/// Image profile fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageOptions {
    /// Width in px (640 by default).
    pub width: u32,
    /// Quality (pixel ratio).
    pub quality: ImageQuality,
    /// Font size.
    pub font_size: ImageFontSize,
    /// Export theme id; `None` = the current theme.
    pub theme: Option<String>,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self {
            width: DEFAULT_IMAGE_WIDTH,
            quality: ImageQuality::Automatic,
            font_size: ImageFontSize::default(),
            theme: None,
        }
    }
}

/// Markdown dialects for "Markdown (other dialects)"
/// (`docs/design/document.md#export-dialects`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MarkdownDialect {
    /// Pandoc Markdown (`markdown`).
    #[default]
    Pandoc,
    /// PHP Markdown Extra (`markdown_phpextra`).
    PhpExtra,
    /// MultiMarkdown (`markdown_mmd`).
    MultiMarkdown,
    /// CommonMark (`commonmark`).
    CommonMark,
    /// GitHub-Flavored Markdown (`gfm`).
    Gfm,
    /// Original Markdown (`markdown_strict`).
    Original,
}

impl MarkdownDialect {
    /// All dialects in template order.
    pub const ALL: [Self; 6] = [
        Self::Pandoc,
        Self::PhpExtra,
        Self::MultiMarkdown,
        Self::CommonMark,
        Self::Gfm,
        Self::Original,
    ];

    /// Pandoc writer name.
    #[must_use]
    pub fn pandoc_name(self) -> &'static str {
        match self {
            Self::Pandoc => "markdown",
            Self::PhpExtra => "markdown_phpextra",
            Self::MultiMarkdown => "markdown_mmd",
            Self::CommonMark => "commonmark",
            Self::Gfm => "gfm",
            Self::Original => "markdown_strict",
        }
    }

    /// English display name.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Pandoc => "Pandoc Markdown",
            Self::PhpExtra => "PHP Markdown Extra",
            Self::MultiMarkdown => "MultiMarkdown",
            Self::CommonMark => "CommonMark",
            Self::Gfm => "GitHub Flavored Markdown",
            Self::Original => "Markdown (original)",
        }
    }
}

/// Output line ending for Pandoc text formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum EolOption {
    /// Platform native.
    #[default]
    Native,
    /// LF.
    Lf,
    /// CRLF.
    Crlf,
}

/// Footnote placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FootnotePosition {
    /// End of document.
    #[default]
    Document,
    /// End of section.
    Section,
    /// End of block.
    Block,
}

/// Heading style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HeadingStyleOption {
    /// `#` headings.
    #[default]
    Atx,
    /// Underlined headings.
    Setext,
}

/// Markdown dialect export fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MarkdownOptions {
    /// Dialect.
    pub dialect: MarkdownDialect,
    /// Hard wrap (off by default).
    pub hard_wrap: bool,
    /// Wrap column (130 by default).
    pub columns: u16,
    /// Line ending.
    pub line_ending: EolOption,
    /// Indentation (tab stop) width, 1–8 (4 by default).
    pub indentation: u8,
    /// ASCII only.
    pub ascii_only: bool,
    /// Reference-style links.
    pub reference_links: bool,
    /// Footnote position.
    pub footnote_position: FootnotePosition,
    /// Heading style.
    pub heading_style: HeadingStyleOption,
    /// Render math as web images (webtex).
    pub webtex: bool,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self {
            dialect: MarkdownDialect::Pandoc,
            hard_wrap: false,
            columns: DEFAULT_WRAP_COLUMNS,
            line_ending: EolOption::Native,
            indentation: 4,
            ascii_only: false,
            reference_links: false,
            footnote_position: FootnotePosition::Document,
            heading_style: HeadingStyleOption::Atx,
            webtex: false,
        }
    }
}

/// A Pandoc output target with its format-specific fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "format"
)]
pub enum PandocTarget {
    /// Word.
    Docx {
        /// Reference style document (`--reference-doc`).
        #[serde(default)]
        reference_doc: String,
    },
    /// OpenOffice.
    Odt {
        /// Template (passed as the ODT reference document).
        #[serde(default)]
        template: String,
    },
    /// RTF.
    Rtf,
    /// Epub.
    Epub {
        /// Custom CSS file.
        #[serde(default)]
        css: String,
        /// Chapter level in the outline (1–6, 3 by default).
        #[serde(default = "default_chapter_level")]
        chapter_level: u8,
    },
    /// LaTeX.
    Latex,
    /// MediaWiki.
    MediaWiki,
    /// reStructuredText.
    Rst,
    /// Textile.
    Textile,
    /// OPML.
    Opml,
    /// PDF through LaTeX.
    PdfLatex {
        /// PDF engine (`pdflatex`, `xelatex`, …); empty = Pandoc's default.
        #[serde(default)]
        engine: String,
        /// LaTeX template.
        #[serde(default)]
        template: String,
        /// Author.
        #[serde(default)]
        author: String,
    },
    /// Markdown (other dialects).
    Markdown(MarkdownOptions),
    /// Pandoc native.
    Native,
    /// Generic Pandoc target.
    Generic {
        /// Pandoc writer name.
        writer: String,
        /// Output extension.
        extension: String,
    },
}

fn default_chapter_level() -> u8 {
    DEFAULT_EPUB_CHAPTER_LEVEL
}

impl PandocTarget {
    /// Pandoc writer (`-t`).
    #[must_use]
    pub fn writer(&self) -> String {
        match self {
            Self::Docx { .. } => "docx".into(),
            Self::Odt { .. } => "odt".into(),
            Self::Rtf => "rtf".into(),
            Self::Epub { .. } => "epub".into(),
            Self::Latex | Self::PdfLatex { .. } => "latex".into(),
            Self::MediaWiki => "mediawiki".into(),
            Self::Rst => "rst".into(),
            Self::Textile => "textile".into(),
            Self::Opml => "opml".into(),
            Self::Markdown(m) => m.dialect.pandoc_name().into(),
            Self::Native => "native".into(),
            Self::Generic { writer, .. } => writer.trim().to_owned(),
        }
    }

    /// Output extension (without the dot).
    #[must_use]
    pub fn extension(&self) -> String {
        match self {
            Self::Docx { .. } => "docx".into(),
            Self::Odt { .. } => "odt".into(),
            Self::Rtf => "rtf".into(),
            Self::Epub { .. } => "epub".into(),
            Self::Latex => "tex".into(),
            Self::MediaWiki => "wiki".into(),
            Self::Rst => "rst".into(),
            Self::Textile => "textile".into(),
            Self::Opml => "opml".into(),
            Self::PdfLatex { .. } => "pdf".into(),
            Self::Markdown(_) => "md".into(),
            Self::Native => "native".into(),
            Self::Generic { extension, .. } => extension.trim().trim_start_matches('.').to_owned(),
        }
    }
}

/// Pandoc profile fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PandocOptions {
    /// Target.
    pub target: PandocTarget,
    /// Extra arguments (split like a command line, no shell involved).
    #[serde(default)]
    pub extra_args: String,
}

/// Save dialog type of a custom command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SaveDialog {
    /// No target is asked for.
    None,
    /// A file target.
    #[default]
    File,
    /// A folder target.
    Folder,
}

/// Custom command profile fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomOptions {
    /// Shell command template.
    pub command: String,
    /// Save dialog type.
    pub dialog: SaveDialog,
    /// Target extension (for [`SaveDialog::File`]).
    pub extension: String,
}

/// A template offered by "Add" in Export Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileTemplate {
    /// Word.
    Docx,
    /// OpenOffice.
    Odt,
    /// RTF.
    Rtf,
    /// Epub.
    Epub,
    /// LaTeX.
    Latex,
    /// MediaWiki.
    MediaWiki,
    /// reStructuredText.
    Rst,
    /// Textile.
    Textile,
    /// OPML.
    Opml,
    /// PDF (via LaTeX / Pandoc).
    PdfLatex,
    /// Markdown in a given dialect.
    Markdown(MarkdownDialect),
    /// Pandoc native.
    Native,
    /// Generic Pandoc.
    Generic,
    /// Custom command.
    Custom,
}

impl ProfileTemplate {
    /// All templates in "Add" menu order (19 entries).
    #[must_use]
    pub fn all() -> Vec<Self> {
        let mut v = vec![
            Self::Docx,
            Self::Odt,
            Self::Rtf,
            Self::Epub,
            Self::Latex,
            Self::MediaWiki,
            Self::Rst,
            Self::Textile,
            Self::Opml,
            Self::PdfLatex,
        ];
        v.extend(MarkdownDialect::ALL.map(Self::Markdown));
        v.extend([Self::Native, Self::Generic, Self::Custom]);
        v
    }

    /// English default name.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Docx => "Word (.docx)".into(),
            Self::Odt => "OpenOffice".into(),
            Self::Rtf => "RTF".into(),
            Self::Epub => "Epub".into(),
            Self::Latex => "LaTeX".into(),
            Self::MediaWiki => "MediaWiki".into(),
            Self::Rst => "reStructuredText".into(),
            Self::Textile => "Textile".into(),
            Self::Opml => "OPML".into(),
            Self::PdfLatex => "PDF (LaTeX)".into(),
            Self::Markdown(d) => d.label().into(),
            Self::Native => "Pandoc Native".into(),
            Self::Generic => "Pandoc".into(),
            Self::Custom => "Custom".into(),
        }
    }

    /// The profile format with default fields.
    #[must_use]
    pub fn format(self) -> ProfileFormat {
        let pandoc = |target| {
            ProfileFormat::Pandoc(PandocOptions {
                target,
                extra_args: String::new(),
            })
        };
        match self {
            Self::Docx => pandoc(PandocTarget::Docx {
                reference_doc: String::new(),
            }),
            Self::Odt => pandoc(PandocTarget::Odt {
                template: String::new(),
            }),
            Self::Rtf => pandoc(PandocTarget::Rtf),
            Self::Epub => pandoc(PandocTarget::Epub {
                css: String::new(),
                chapter_level: DEFAULT_EPUB_CHAPTER_LEVEL,
            }),
            Self::Latex => pandoc(PandocTarget::Latex),
            Self::MediaWiki => pandoc(PandocTarget::MediaWiki),
            Self::Rst => pandoc(PandocTarget::Rst),
            Self::Textile => pandoc(PandocTarget::Textile),
            Self::Opml => pandoc(PandocTarget::Opml),
            Self::PdfLatex => pandoc(PandocTarget::PdfLatex {
                engine: String::new(),
                template: String::new(),
                author: String::new(),
            }),
            Self::Markdown(dialect) => pandoc(PandocTarget::Markdown(MarkdownOptions {
                dialect,
                ..MarkdownOptions::default()
            })),
            Self::Native => pandoc(PandocTarget::Native),
            Self::Generic => pandoc(PandocTarget::Generic {
                writer: String::new(),
                extension: String::new(),
            }),
            Self::Custom => ProfileFormat::Custom(CustomOptions::default()),
        }
    }
}

/// The four built-in profiles in menu order.
#[must_use]
pub fn builtin_profiles() -> Vec<ExportProfile> {
    let p = |id: &str, name: &str, format| ExportProfile {
        id: id.into(),
        name: name.into(),
        format,
        after: AfterExport::default(),
    };
    vec![
        p("pdf", "PDF", ProfileFormat::Pdf(PdfOptions::default())),
        p("html", "HTML", ProfileFormat::Html(HtmlOptions::default())),
        p(
            "html-plain",
            "HTML (without styles)",
            ProfileFormat::HtmlPlain(HtmlPlainOptions::default()),
        ),
        p(
            "image",
            "Image",
            ProfileFormat::Image(ImageOptions::default()),
        ),
    ]
}

/// The default user list: Word, OpenOffice, RTF, Epub, LaTeX, MediaWiki,
/// reStructuredText, Textile, OPML.
#[must_use]
pub fn default_user_profiles() -> Vec<ExportProfile> {
    [
        ("docx", ProfileTemplate::Docx),
        ("odt", ProfileTemplate::Odt),
        ("rtf", ProfileTemplate::Rtf),
        ("epub", ProfileTemplate::Epub),
        ("latex", ProfileTemplate::Latex),
        ("mediawiki", ProfileTemplate::MediaWiki),
        ("rst", ProfileTemplate::Rst),
        ("textile", ProfileTemplate::Textile),
        ("opml", ProfileTemplate::Opml),
    ]
    .into_iter()
    .map(|(id, t)| ExportProfile {
        id: id.into(),
        name: t.name(),
        format: t.format(),
        after: AfterExport::default(),
    })
    .collect()
}

/// A validation problem (`field` is a stable dotted path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    /// Profile id.
    pub profile: String,
    /// Field path.
    pub field: &'static str,
}

/// Errors of profile list operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileListError {
    /// Built-in profiles cannot be deleted, renamed or moved.
    #[error("built-in profiles cannot be changed this way")]
    Builtin,
    /// No profile with this id.
    #[error("unknown profile")]
    Unknown,
    /// The name is empty.
    #[error("empty name")]
    EmptyName,
}

impl ExportSettings {
    /// Reads the stored `export` preference group, normalizing it. Unknown
    /// or malformed content falls back to defaults; `diagnostics` receives
    /// one dotted key per repaired field.
    #[must_use]
    pub fn from_value(value: &serde_json::Value, diagnostics: &mut Vec<String>) -> Self {
        let mut s = if value.as_object().is_none_or(serde_json::Map::is_empty) {
            Self::default()
        } else {
            match serde_json::from_value::<Self>(value.clone()) {
                Ok(s) => s,
                Err(_) => {
                    diagnostics.push("export".into());
                    Self::default()
                }
            }
        };
        s.normalize(diagnostics);
        s
    }

    /// Serializes for storage.
    #[must_use]
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Repairs invalid values, restores built-ins in fixed order and removes
    /// duplicate ids.
    pub fn normalize(&mut self, diagnostics: &mut Vec<String>) {
        let mut builtins = builtin_profiles();
        for b in &mut builtins {
            if let Some(stored) = self.profiles.iter().find(|p| p.id == b.id) {
                // Keep stored fields only when the stored format matches.
                if std::mem::discriminant(&stored.format) == std::mem::discriminant(&b.format) {
                    b.format = stored.format.clone();
                    b.after = stored.after.clone();
                } else {
                    diagnostics.push(format!("export.profiles.{}", b.id));
                }
            }
        }
        let mut seen: Vec<String> = BUILTIN_IDS.iter().map(|s| (*s).to_owned()).collect();
        let mut users = Vec::new();
        for p in self.profiles.drain(..) {
            if p.is_builtin() {
                continue;
            }
            if seen.contains(&p.id) || p.id.trim().is_empty() {
                diagnostics.push(format!("export.profiles.{}", p.id));
                continue;
            }
            if matches!(
                p.format,
                ProfileFormat::Pdf(_)
                    | ProfileFormat::Html(_)
                    | ProfileFormat::HtmlPlain(_)
                    | ProfileFormat::Image(_)
            ) {
                diagnostics.push(format!("export.profiles.{}", p.id));
                continue;
            }
            seen.push(p.id.clone());
            users.push(p);
        }
        builtins.extend(users);
        self.profiles = builtins;
        for p in &mut self.profiles {
            normalize_format(&p.id, &mut p.format, diagnostics);
        }
    }

    /// Profile by id.
    #[must_use]
    pub fn profile(&self, id: &str) -> Option<&ExportProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Adds a user profile from a template; returns its id.
    pub fn add_profile(&mut self, template: ProfileTemplate) -> String {
        let mut n = 1;
        let id = loop {
            let id = format!("user-{n}");
            if self.profile(&id).is_none() {
                break id;
            }
            n += 1;
        };
        self.profiles.push(ExportProfile {
            id: id.clone(),
            name: template.name(),
            format: template.format(),
            after: AfterExport::default(),
        });
        id
    }

    /// Removes a user profile.
    ///
    /// # Errors
    ///
    /// Built-in or unknown profiles.
    pub fn remove_profile(&mut self, id: &str) -> Result<ExportProfile, ProfileListError> {
        let i = self.user_index(id)?;
        if self.last_export.as_ref().is_some_and(|l| l.profile == id) {
            self.last_export = None;
        }
        Ok(self.profiles.remove(i))
    }

    /// Renames a user profile.
    ///
    /// # Errors
    ///
    /// Built-in or unknown profiles, empty names.
    pub fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), ProfileListError> {
        let i = self.user_index(id)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(ProfileListError::EmptyName);
        }
        name.clone_into(&mut self.profiles[i].name);
        Ok(())
    }

    /// Moves a user profile to position `to` within the user list.
    ///
    /// # Errors
    ///
    /// Built-in or unknown profiles.
    pub fn move_profile(&mut self, id: &str, to: usize) -> Result<(), ProfileListError> {
        let i = self.user_index(id)?;
        let p = self.profiles.remove(i);
        let first_user = BUILTIN_IDS.len();
        let to = (first_user + to).min(self.profiles.len());
        self.profiles.insert(to, p);
        Ok(())
    }

    fn user_index(&self, id: &str) -> Result<usize, ProfileListError> {
        let i = self
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or(ProfileListError::Unknown)?;
        if self.profiles[i].is_builtin() {
            return Err(ProfileListError::Builtin);
        }
        Ok(i)
    }

    /// Validates every profile; an empty list means all are usable.
    #[must_use]
    pub fn validate(&self) -> Vec<ValidationIssue> {
        self.profiles.iter().flat_map(validate_profile).collect()
    }

    /// Records a successful export for "Export with Previous Settings".
    pub fn record_export(&mut self, profile: &str, target: &Path, source: Option<&Path>) {
        self.last_export = Some(LastExport {
            profile: profile.to_owned(),
            target: target.to_path_buf(),
            source: source.map(Path::to_path_buf),
        });
    }

    /// The previous export to repeat for the document at `source` (X08):
    /// the previous profile, and its target when the source is the same
    /// document; for another document, the same folder and extension with
    /// this document's name.
    #[must_use]
    pub fn previous_export(&self, source: Option<&Path>, title: &str) -> Option<LastExport> {
        let last = self.last_export.as_ref()?;
        let profile = self.profile(&last.profile)?;
        if last.source.as_deref() == source && source.is_some() {
            return Some(last.clone());
        }
        let dir = last
            .target
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let stem = source
            .and_then(Path::file_stem)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| sanitize_file_name(title));
        let target = match profile.extension() {
            Some(ext) if !ext.is_empty() => dir.join(format!("{stem}.{ext}")),
            _ => last.target.clone(),
        };
        Some(LastExport {
            profile: last.profile.clone(),
            target,
            source: source.map(Path::to_path_buf),
        })
    }

    /// Suggested target for exporting `source` with `profile`: the default
    /// directory rule plus `<name>.<ext>`. `fallback_dir` is used for
    /// untitled documents without a previous export (e.g. Documents).
    #[must_use]
    pub fn suggest_target(
        &self,
        profile: &ExportProfile,
        source: Option<&Path>,
        title: &str,
        fallback_dir: &Path,
    ) -> PathBuf {
        let source_dir = source.and_then(Path::parent).map(Path::to_path_buf);
        let last_dir = self
            .last_export
            .as_ref()
            .and_then(|l| l.target.parent().map(Path::to_path_buf));
        let dir = match &self.default_dir {
            DefaultDir::Custom(d) => d.clone(),
            DefaultDir::SameAsSource => source_dir.unwrap_or_else(|| fallback_dir.to_path_buf()),
            DefaultDir::Automatic => source_dir
                .or(last_dir)
                .unwrap_or_else(|| fallback_dir.to_path_buf()),
        };
        let stem = source
            .and_then(Path::file_stem)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| sanitize_file_name(title));
        match profile.extension() {
            Some(ext) if !ext.is_empty() => dir.join(format!("{stem}.{ext}")),
            _ => dir.join(stem),
        }
    }
}

/// Replaces characters that are invalid in file names.
#[must_use]
pub fn sanitize_file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.').to_owned();
    if s.is_empty() { "Untitled".into() } else { s }
}

fn normalize_format(id: &str, f: &mut ProfileFormat, d: &mut Vec<String>) {
    let mut fix = |field: &str| d.push(format!("export.profiles.{id}.{field}"));
    match f {
        ProfileFormat::Pdf(p) => {
            if !p.paper.valid() {
                fix("paper");
                p.paper = Paper::A4;
            }
            if let Margins::Custom {
                top,
                bottom,
                left,
                right,
            } = &mut p.margins
            {
                let (w, h) = p.paper.size_mm();
                let bad = |v: f32| !v.is_finite() || v < 0.0;
                if bad(*top)
                    || bad(*bottom)
                    || bad(*left)
                    || bad(*right)
                    || *left + *right >= w - 10.0
                    || *top + *bottom >= h - 10.0
                {
                    fix("margins");
                    p.margins = Margins::Default;
                }
            }
        }
        ProfileFormat::Image(i) => {
            if !IMAGE_WIDTH_RANGE.contains(&i.width) {
                fix("width");
                i.width = i
                    .width
                    .clamp(*IMAGE_WIDTH_RANGE.start(), *IMAGE_WIDTH_RANGE.end());
            }
            if let ImageFontSize::Custom(px) = &mut i.font_size
                && !IMAGE_FONT_SIZE_RANGE.contains(px)
            {
                fix("fontSize");
                *px = if px.is_finite() {
                    px.clamp(*IMAGE_FONT_SIZE_RANGE.start(), *IMAGE_FONT_SIZE_RANGE.end())
                } else {
                    DEFAULT_IMAGE_FONT_SIZE
                };
            }
        }
        ProfileFormat::Pandoc(PandocOptions { target, .. }) => match target {
            PandocTarget::Epub { chapter_level, .. } if !(1..=6).contains(chapter_level) => {
                fix("chapterLevel");
                *chapter_level = (*chapter_level).clamp(1, 6);
            }
            PandocTarget::Markdown(m) => {
                if m.columns == 0 {
                    fix("columns");
                    m.columns = DEFAULT_WRAP_COLUMNS;
                }
                if !(1..=8).contains(&m.indentation) {
                    fix("indentation");
                    m.indentation = 4;
                }
            }
            _ => {}
        },
        ProfileFormat::Html(_) | ProfileFormat::HtmlPlain(_) | ProfileFormat::Custom(_) => {}
    }
}

/// Validates one profile (fields that cannot be repaired automatically).
#[must_use]
pub fn validate_profile(p: &ExportProfile) -> Vec<ValidationIssue> {
    let mut v = Vec::new();
    let mut issue = |field| {
        v.push(ValidationIssue {
            profile: p.id.clone(),
            field,
        });
    };
    if p.name.trim().is_empty() {
        issue("name");
    }
    match &p.format {
        ProfileFormat::Pandoc(o) => {
            if let PandocTarget::Generic { writer, extension } = &o.target {
                if writer.trim().is_empty() {
                    issue("writer");
                }
                if extension.trim().trim_start_matches('.').is_empty() {
                    issue("extension");
                }
            }
            if crate::pandoc::split_args(&o.extra_args).is_err() {
                issue("extraArgs");
            }
        }
        ProfileFormat::Custom(c) => {
            if c.command.trim().is_empty() {
                issue("command");
            }
            if c.dialog == SaveDialog::File && c.extension.trim().trim_start_matches('.').is_empty()
            {
                issue("extension");
            }
        }
        ProfileFormat::Pdf(_)
        | ProfileFormat::Html(_)
        | ProfileFormat::HtmlPlain(_)
        | ProfileFormat::Image(_) => {}
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn defaults_match_spec() {
        let s = ExportSettings::default();
        let ids: Vec<&str> = s.profiles.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "pdf",
                "html",
                "html-plain",
                "image",
                "docx",
                "odt",
                "rtf",
                "epub",
                "latex",
                "mediawiki",
                "rst",
                "textile",
                "opml"
            ]
        );
        assert!(!s.open_location_after_export);
        assert!(!s.read_yaml_overrides);
        assert_eq!(s.default_dir, DefaultDir::Automatic);
        let Some(ProfileFormat::Pdf(pdf)) = s.profile("pdf").map(|p| &p.format) else {
            panic!("pdf");
        };
        assert_eq!(pdf.paper, Paper::A4);
        assert_eq!(pdf.margins.mm(), (16.0, 16.0, 16.0, 16.0));
        assert!(pdf.header.is_empty() && pdf.footer.is_empty());
        assert!(!pdf.page_break_top_level);
        let Some(ProfileFormat::Image(img)) = s.profile("image").map(|p| &p.format) else {
            panic!("image");
        };
        assert_eq!(img.width, 640);
        assert_eq!(img.quality, ImageQuality::Automatic);
        assert_eq!(img.font_size, ImageFontSize::Custom(24.0));
        let Some(ProfileFormat::Pandoc(epub)) = s.profile("epub").map(|p| &p.format) else {
            panic!("epub");
        };
        assert_eq!(
            epub.target,
            PandocTarget::Epub {
                css: String::new(),
                chapter_level: 3
            }
        );
        let md = MarkdownOptions::default();
        assert!(!md.hard_wrap);
        assert_eq!(md.columns, 130);
        assert_eq!(ProfileTemplate::all().len(), 19);
    }

    #[test]
    fn builtins_cannot_be_removed_renamed_or_moved() {
        let mut s = ExportSettings::default();
        assert_eq!(s.remove_profile("pdf"), Err(ProfileListError::Builtin));
        assert_eq!(
            s.rename_profile("html", "x"),
            Err(ProfileListError::Builtin)
        );
        assert_eq!(s.move_profile("image", 3), Err(ProfileListError::Builtin));
        assert!(s.remove_profile("docx").is_ok());
        assert_eq!(
            s.rename_profile("odt", "  "),
            Err(ProfileListError::EmptyName)
        );
        assert!(s.rename_profile("odt", "ODT").is_ok());
        assert!(s.move_profile("opml", 0).is_ok());
        assert_eq!(s.profiles[4].id, "opml");
        let id = s.add_profile(ProfileTemplate::Custom);
        assert_eq!(id, "user-1");
        assert_eq!(s.add_profile(ProfileTemplate::Native), "user-2");
    }

    #[test]
    fn round_trips_and_normalizes() {
        let mut s = ExportSettings::default();
        s.add_profile(ProfileTemplate::Markdown(MarkdownDialect::Gfm));
        let v = s.to_value();
        let mut d = Vec::new();
        assert_eq!(ExportSettings::from_value(&v, &mut d), s);
        assert!(d.is_empty(), "{d:?}");

        // Built-ins are restored, invalid values repaired.
        let v = serde_json::json!({
            "profiles": [
                {"id": "image", "name": "x", "format": {"type": "image", "width": 5, "fontSize": {"kind": "custom", "px": 1000.0}}},
                {"id": "e", "name": "E", "format": {"type": "pandoc", "target": {"format": "epub", "chapterLevel": 9}}},
                {"id": "e", "name": "dup", "format": {"type": "pandoc", "target": {"format": "rtf"}}},
            ]
        });
        let mut d = Vec::new();
        let s = ExportSettings::from_value(&v, &mut d);
        assert_eq!(s.profiles.len(), 5);
        let Some(ProfileFormat::Image(i)) = s.profile("image").map(|p| &p.format) else {
            panic!()
        };
        assert_eq!(i.width, 100);
        assert_eq!(i.font_size, ImageFontSize::Custom(96.0));
        let Some(ProfileFormat::Pandoc(e)) = s.profile("e").map(|p| &p.format) else {
            panic!()
        };
        assert!(matches!(
            e.target,
            PandocTarget::Epub {
                chapter_level: 6,
                ..
            }
        ));
        assert!(d.contains(&"export.profiles.e".to_owned()));
        let mut d = Vec::new();
        let _ = ExportSettings::from_value(&serde_json::json!({"profiles": 3}), &mut d);
        assert_eq!(d, ["export"]);
    }

    #[test]
    fn validates_unrepairable_fields() {
        let mut s = ExportSettings::default();
        let g = s.add_profile(ProfileTemplate::Generic);
        let c = s.add_profile(ProfileTemplate::Custom);
        let fields: Vec<(String, &str)> = s
            .validate()
            .into_iter()
            .map(|i| (i.profile, i.field))
            .collect();
        assert_eq!(
            fields,
            [
                (g.clone(), "writer"),
                (g, "extension"),
                (c.clone(), "command"),
                (c, "extension")
            ]
        );
    }

    #[test]
    fn yaml_overrides_presentation_fields_only() {
        let mut pdf = PdfOptions::default();
        let f = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        pdf.apply_yaml(&[
            f("paper", "US Letter"),
            f("margin", "20mm"),
            f("margin-left", "5"),
            f("header", "${title}"),
            f("footer", "Page ${pageNo} / ${totalPages}"),
            f("append-body", "<p>x</p>"),
            f("command", "rm -rf /"),
        ]);
        assert_eq!(pdf.paper, Paper::Letter);
        assert_eq!(pdf.margins.mm(), (20.0, 20.0, 5.0, 20.0));
        assert_eq!(pdf.header, "${title}");
        assert_eq!(pdf.append_html, "<p>x</p>");
        pdf.apply_yaml(&[f("paper", "100x150"), f("margin", "bad")]);
        assert_eq!(
            pdf.paper,
            Paper::Custom {
                width: 100.0,
                height: 150.0
            }
        );
        pdf.apply_yaml(&[f("paper", "1x1")]);
        assert!(matches!(pdf.paper, Paper::Custom { .. }));
        let mut html = HtmlOptions::default();
        html.apply_yaml(&[f("append-head", "<meta>"), f("append-body", "<b>")]);
        assert_eq!(
            (html.append_head.as_str(), html.append_body.as_str()),
            ("<meta>", "<b>")
        );
    }

    #[test]
    fn targets_and_previous_export() {
        let mut s = ExportSettings::default();
        let pdf = s.profile("pdf").cloned();
        let Some(pdf) = pdf else { panic!() };
        let src = PathBuf::from("/notes/a.md");
        let fb = PathBuf::from("/home/docs");
        assert_eq!(
            s.suggest_target(&pdf, Some(&src), "A", &fb),
            PathBuf::from("/notes").join("a.pdf")
        );
        assert_eq!(
            s.suggest_target(&pdf, None, "My: Title", &fb),
            fb.join("My_ Title.pdf")
        );
        s.record_export("pdf", Path::new("/out/a.pdf"), Some(&src));
        assert_eq!(
            s.suggest_target(&pdf, None, "B", &fb),
            PathBuf::from("/out").join("B.pdf")
        );
        // X08: same document → same profile and target.
        assert_eq!(
            s.previous_export(Some(&src), "A"),
            Some(LastExport {
                profile: "pdf".into(),
                target: "/out/a.pdf".into(),
                source: Some(src.clone()),
            })
        );
        let other = PathBuf::from("/notes/b.md");
        assert_eq!(
            s.previous_export(Some(&other), "B").map(|l| l.target),
            Some(PathBuf::from("/out").join("b.pdf"))
        );
        s.default_dir = DefaultDir::Custom("/fixed".into());
        assert_eq!(
            s.suggest_target(&pdf, Some(&src), "A", &fb),
            PathBuf::from("/fixed").join("a.pdf")
        );
    }
}
