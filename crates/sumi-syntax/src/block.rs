//! Block node model.

use std::ops::Range;

/// Stable node identity within a document session.
///
/// IDs are unique, never reused, and independent of heading text, file name or
/// array position (`docs/design/document.md#core-records`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

/// Column alignment of a table column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Align {
    /// No colon in the delimiter row.
    #[default]
    None,
    /// `:---`
    Left,
    /// `:---:`
    Center,
    /// `---:`
    Right,
}

/// GitHub-style alert type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CalloutKind {
    /// `[!NOTE]`
    Note,
    /// `[!TIP]`
    Tip,
    /// `[!IMPORTANT]`
    Important,
    /// `[!WARNING]`
    Warning,
    /// `[!CAUTION]`
    Caution,
}

impl CalloutKind {
    /// Parses the marker word (case-insensitive, without `[!` `]`).
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        match word.to_ascii_uppercase().as_str() {
            "NOTE" => Some(Self::Note),
            "TIP" => Some(Self::Tip),
            "IMPORTANT" => Some(Self::Important),
            "WARNING" => Some(Self::Warning),
            "CAUTION" => Some(Self::Caution),
            _ => None,
        }
    }

    /// Marker word in canonical upper case.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Note => "NOTE",
            Self::Tip => "TIP",
            Self::Important => "IMPORTANT",
            Self::Warning => "WARNING",
            Self::Caution => "CAUTION",
        }
    }
}

/// Delimiter style of a math block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MathDelimiter {
    /// `$$` on its own lines.
    Dollars,
    /// `\[` … `\]` on their own lines.
    Brackets,
}

/// Block node type (`docs/design/document.md#block-types`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// Paragraph.
    Paragraph,
    /// ATX or Setext heading.
    Heading {
        /// 1–6.
        level: u8,
        /// Setext underline style.
        setext: bool,
    },
    /// Block quote.
    BlockQuote,
    /// GitHub-style alert (a block quote whose first line is `[!TYPE]`).
    Callout(CalloutKind),
    /// Ordered or unordered list.
    List {
        /// Ordered list.
        ordered: bool,
        /// Start number for ordered lists.
        start: u64,
        /// Bullet char (`-`, `+`, `*`) or ordered delimiter (`.`, `)`).
        delimiter: char,
        /// No blank lines between items or their children.
        tight: bool,
    },
    /// List item.
    ListItem {
        /// `Some(checked)` for task items.
        task: Option<bool>,
    },
    /// Backtick or tilde fence.
    CodeFence {
        /// `` ` `` or `~`.
        fence: char,
        /// Opening fence length.
        fence_len: usize,
        /// Whether a closing fence was found.
        closed: bool,
    },
    /// Indented code block (preserved, not interactively created).
    IndentedCode,
    /// GFM table.
    Table {
        /// Column alignments from the delimiter row.
        aligns: Vec<Align>,
    },
    /// Table row (structure child of a table).
    TableRow {
        /// The header row.
        header: bool,
    },
    /// Table cell (structure child of a row).
    TableCell {
        /// Column alignment.
        align: Align,
    },
    /// Display math block.
    MathBlock {
        /// Delimiter style.
        delimiter: MathDelimiter,
    },
    /// Raw HTML block.
    HtmlBlock,
    /// YAML front matter at the start of the file.
    FrontMatter,
    /// Link reference definition `[label]: url "title"`.
    LinkRefDef,
    /// Footnote definition `[^label]: …` (container).
    FootnoteDef,
    /// Thematic break.
    ThematicBreak,
    /// `[TOC]` block.
    Toc,
}

impl BlockKind {
    /// Whether the block holds child blocks rather than text.
    #[must_use]
    pub fn is_container(&self) -> bool {
        matches!(
            self,
            Self::BlockQuote
                | Self::Callout(_)
                | Self::List { .. }
                | Self::ListItem { .. }
                | Self::FootnoteDef
                | Self::Table { .. }
                | Self::TableRow { .. }
        )
    }

    /// Whether the block's content is parsed as inline Markdown.
    #[must_use]
    pub fn has_inline_content(&self) -> bool {
        matches!(
            self,
            Self::Paragraph | Self::Heading { .. } | Self::TableCell { .. }
        )
    }

    /// Whether the content is literal text (code, math, HTML, YAML).
    #[must_use]
    pub fn is_literal(&self) -> bool {
        matches!(
            self,
            Self::CodeFence { .. }
                | Self::IndentedCode
                | Self::MathBlock { .. }
                | Self::HtmlBlock
                | Self::FrontMatter
        )
    }

    /// Short stable name used in diagnostics and tests.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Paragraph => "paragraph",
            Self::Heading { .. } => "heading",
            Self::BlockQuote => "blockquote",
            Self::Callout(_) => "callout",
            Self::List { .. } => "list",
            Self::ListItem { .. } => "list_item",
            Self::CodeFence { .. } => "code_fence",
            Self::IndentedCode => "indented_code",
            Self::Table { .. } => "table",
            Self::TableRow { .. } => "table_row",
            Self::TableCell { .. } => "table_cell",
            Self::MathBlock { .. } => "math_block",
            Self::HtmlBlock => "html_block",
            Self::FrontMatter => "front_matter",
            Self::LinkRefDef => "link_ref_def",
            Self::FootnoteDef => "footnote_def",
            Self::ThematicBreak => "thematic_break",
            Self::Toc => "toc",
        }
    }
}

/// A block node. All ranges are scalar offsets into the document text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Stable identity.
    pub id: NodeId,
    /// Type.
    pub kind: BlockKind,
    /// Parent index in [`crate::SyntaxTree::blocks`].
    pub parent: Option<usize>,
    /// Child indices in document order.
    pub children: Vec<usize>,
    /// Full source range: from the block's first marker/content scalar to the end
    /// of its last line (excluding the trailing LF). Container prefixes of
    /// continuation lines (`> `, list indentation) fall inside the range.
    pub range: Range<usize>,
    /// Range of the opening marker (`# `, `> `, `- `, `1. `, fence line, `$$`,
    /// `[^x]: `) where applicable; empty otherwise.
    pub marker: Range<usize>,
    /// Content segments, one per source line, with container prefixes and
    /// leaf markers removed. Literal blocks list body lines; inline blocks list
    /// text lines; containers list nothing.
    pub lines: Vec<Range<usize>>,
    /// Kind-specific auxiliary range: fence info string, task checkbox, callout
    /// marker line, reference label, heading attribute block or table delimiter row.
    pub aux: Range<usize>,
    /// Closing marker range (closing fence, `$$`, setext underline, closing `#`s).
    pub closing: Range<usize>,
    /// Revision of the document when this block's text last changed.
    pub revision: u64,
}

impl Block {
    /// Range spanned by the content lines (empty at `range.end` if none).
    #[must_use]
    pub fn content_range(&self) -> Range<usize> {
        match (self.lines.first(), self.lines.last()) {
            (Some(first), Some(last)) => first.start..last.end,
            _ => self.range.end..self.range.end,
        }
    }
}
