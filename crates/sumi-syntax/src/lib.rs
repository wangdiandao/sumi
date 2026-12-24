//! Sumi Markdown dialect.
//!
//! The dialect is CommonMark 0.31.2 + GFM (tables, task lists, strikethrough,
//! autolinks) plus Sumi extensions: front matter, block/inline math, footnotes,
//! `[TOC]`, GitHub-style alerts, highlight / sub / superscript, underline,
//! Emoji shortcodes and attribute blocks
//! (`docs/design/document.md#markdown-language-syntax-rules`).
//!
//! The crate offers:
//! - [`SyntaxTree::parse`] / [`SyntaxTree::reparse`]: block structure with scalar
//!   ranges, incremental reparse to the minimal stable region and node
//!   identity reuse;
//! - [`parse_inlines`]: inline tokens for a text leaf;
//! - fidelity helpers: everything is described by ranges into the original
//!   text, so unedited regions are always written back verbatim.

mod block;
mod emoji;
mod html_block;
mod inline;
mod parser;
mod tree;

pub use block::{Align, Block, BlockKind, CalloutKind, MathDelimiter, NodeId};
pub use emoji::{EmojiMatch, search_emoji};
pub use inline::{InlineKind, InlineToken, LinkForm, parse_inlines, visible_text};
pub use parser::is_thematic_break;
pub use tree::{IdAllocator, LinkDefinition, SyntaxTree, TextChange, TreeDiff, normalize_label};

/// Dialect switches derived from the effective settings
/// (`docs/design/product.md#default-state`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)]
pub struct ParseOptions {
    /// Strict mode (ATX headings require a space after `#`).
    pub strict: bool,
    /// YAML front matter at the start of the file.
    pub front_matter: bool,
    /// GFM tables.
    pub tables: bool,
    /// Task list items.
    pub task_lists: bool,
    /// `~~strikethrough~~`.
    pub strikethrough: bool,
    /// Footnotes.
    pub footnotes: bool,
    /// `[TOC]` blocks.
    pub toc: bool,
    /// Bare URL / `www.` autolinks.
    pub autolink: bool,
    /// `$…$` inline math.
    pub inline_math: bool,
    /// Permissive legacy `$` inline math rules.
    pub legacy_inline_math: bool,
    /// `\(…\)` and `\[…\]` delimiters.
    pub latex_delimiters: bool,
    /// GitHub-style alerts.
    pub callouts: bool,
    /// `==highlight==`.
    pub highlight: bool,
    /// `~subscript~`.
    pub subscript: bool,
    /// `^superscript^`.
    pub superscript: bool,
    /// `:emoji:` shortcodes.
    pub emoji: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            strict: true,
            front_matter: true,
            tables: true,
            task_lists: true,
            strikethrough: true,
            footnotes: true,
            toc: true,
            autolink: true,
            inline_math: false,
            legacy_inline_math: false,
            latex_delimiters: true,
            callouts: false,
            highlight: false,
            subscript: false,
            superscript: false,
            emoji: true,
        }
    }
}

/// Parses the inline tokens of block `idx` of `tree` over `text`.
#[must_use]
pub fn block_inlines(
    tree: &SyntaxTree,
    idx: usize,
    text: &str,
    index: &sumi_text::ScalarIndex<'_>,
    opts: &ParseOptions,
) -> Vec<InlineToken> {
    let block = tree.block(idx);
    if !block.kind.has_inline_content() {
        return Vec::new();
    }
    let lines: Vec<(usize, &str)> = block
        .lines
        .iter()
        .map(|l| (l.start, &text[index.to_byte(l.start)..index.to_byte(l.end)]))
        .collect();
    parse_inlines(&lines, opts, &|label| {
        tree.resolve_link(label)
            .map(|d| (d.dest.clone(), d.title.clone()))
    })
}

#[cfg(test)]
mod tests;
