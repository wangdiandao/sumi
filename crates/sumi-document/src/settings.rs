//! Effective settings consumed by editing commands. `sumi-config` produces
//! this from the layered preferences; defaults follow
//! `docs/design/product.md#default-state`.

use sumi_syntax::ParseOptions;

/// Heading style for newly created headings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HeadingStyle {
    /// `# Title` (default).
    #[default]
    Atx,
    /// `# Title #`
    AtxClosed,
    /// `Title` + `===`/`---` underline of fixed length.
    Setext,
    /// `Title` + underline matching the title width.
    SetextVariable,
}

/// Ordered list numbering for new items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OrderedNumbering {
    /// `1. 2. 3.` (default).
    #[default]
    Increment,
    /// `1. 1. 1.`
    Repeat,
}

/// Effective editing settings.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct EditSettings {
    /// Dialect switches.
    pub parse: ParseOptions,
    /// Auto-pair brackets and quotes (default on).
    pub auto_pair_brackets: bool,
    /// Auto-pair common Markdown syntax (default off).
    pub auto_pair_markdown: bool,
    /// Bullet for new unordered lists (default `-`).
    pub bullet: char,
    /// Ordered numbering for new items.
    pub ordered_numbering: OrderedNumbering,
    /// Heading style for new headings.
    pub heading_style: HeadingStyle,
    /// Code indent size (default 4).
    pub code_indent: usize,
    /// Smart quotes (default off).
    pub smart_quotes: bool,
    /// Smart dashes (default off).
    pub smart_dashes: bool,
    /// Copy Markdown source as plain text (default on).
    pub copy_markdown_as_plain: bool,
}

impl Default for EditSettings {
    fn default() -> Self {
        Self {
            parse: ParseOptions::default(),
            auto_pair_brackets: true,
            auto_pair_markdown: false,
            bullet: '-',
            ordered_numbering: OrderedNumbering::Increment,
            heading_style: HeadingStyle::Atx,
            code_indent: 4,
            smart_quotes: false,
            smart_dashes: false,
            copy_markdown_as_plain: true,
        }
    }
}
