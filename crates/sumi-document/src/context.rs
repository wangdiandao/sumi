//! What surrounds the selection: enabling conditions of commands and the
//! visible text of a selection.

use crate::commands::{Ctx, target_at};
use crate::document::Document;
use std::ops::Range;
use sumi_syntax::{BlockKind, InlineKind, InlineToken};

/// Enabling conditions and targets at the caret.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaretContext {
    /// Inside a table.
    pub table: bool,
    /// Inside a code block.
    pub code: bool,
    /// Destination of the link at the caret.
    pub link: Option<String>,
    /// Source of the image at the caret.
    pub image: Option<String>,
    /// The emoji glyph at the caret.
    pub emoji: Option<&'static str>,
}

/// Describes the position of the caret (or of the selection start).
#[must_use]
pub fn caret_context(doc: &Document) -> CaretContext {
    let ctx = Ctx::new(doc);
    let range = doc.selection().ordered();
    let Some(leaf) = ctx.leaf_at(range.start) else {
        return CaretContext::default();
    };
    let mut out = CaretContext {
        table: ctx
            .ancestor(leaf, |k| matches!(k, BlockKind::Table { .. }))
            .is_some(),
        code: crate::code_source_at(doc).is_some(),
        ..CaretContext::default()
    };
    if ctx.block(leaf).kind.has_inline_content() {
        let tokens = ctx.inlines(leaf);
        if let Some(t) = target_at(&tokens, &range, false)
            && let InlineKind::Link { dest, .. } | InlineKind::Autolink { dest } = &t.kind
        {
            out.link = Some(dest.clone());
        }
        // The caret next to an image or emoji counts as on it: both are
        // atomic, so a click lands on one of their edges.
        out.image = find(&tokens, &range, &|t| match &t.kind {
            InlineKind::Image { dest, .. } => Some(dest.clone()),
            _ => None,
        });
        out.emoji = find(&tokens, &range, &|t| match &t.kind {
            InlineKind::Emoji { glyph, .. } => Some(*glyph),
            _ => None,
        });
    }
    out
}

fn find<T>(
    tokens: &[InlineToken],
    range: &Range<usize>,
    pick: &dyn Fn(&InlineToken) -> Option<T>,
) -> Option<T> {
    tokens.iter().find_map(|t| {
        if t.raw.start > range.start || range.end > t.raw.end {
            return None;
        }
        pick(t).or_else(|| find(&t.children, range, pick))
    })
}

/// The visible text of `range`: no delimiters, link targets or block markers.
/// Table cells are separated by tabs, table rows and list items by a line
/// break, other blocks by a blank line.
#[must_use]
pub fn plain_text(doc: &Document, range: &Range<usize>) -> String {
    let ctx = Ctx::new(doc);
    let tree = doc.tree();
    let mut out = String::new();
    let mut previous: Option<usize> = None;
    for (i, b) in tree.blocks().iter().enumerate() {
        if b.kind.is_container() || b.kind == BlockKind::ThematicBreak {
            continue;
        }
        let text = if b.kind.has_inline_content() {
            let content = b.content_range();
            let cell = matches!(b.kind, BlockKind::TableCell { .. });
            let touches = content.start < range.end && range.start < content.end
                || cell && range.start <= content.start && content.end <= range.end;
            if !touches {
                continue;
            }
            let mut s = String::new();
            visible(&ctx, &ctx.inlines(i), range, &mut s);
            s
        } else {
            if b.range.start >= range.end || b.range.end <= range.start {
                continue;
            }
            let lines: Vec<&str> = b
                .lines
                .iter()
                .filter(|l| l.start <= range.end && range.start <= l.end)
                .map(|l| ctx.slice(clip(l, range)))
                .collect();
            lines.join("\n")
        };
        if let Some(p) = previous {
            out.push_str(separator(&ctx, p, i));
        }
        out.push_str(&text);
        previous = Some(i);
    }
    out
}

fn clip(r: &Range<usize>, by: &Range<usize>) -> Range<usize> {
    let start = r.start.max(by.start).min(r.end);
    start..r.end.min(by.end).max(start)
}

fn separator(ctx: &Ctx<'_>, a: usize, b: usize) -> &'static str {
    let (x, y) = (ctx.block(a), ctx.block(b));
    let table = |i| ctx.ancestor(i, |k| matches!(k, BlockKind::Table { .. }));
    if table(a).is_some() && table(a) == table(b) {
        return if x.parent == y.parent { "\t" } else { "\n" };
    }
    let list = |i| ctx.ancestor(i, |k| matches!(k, BlockKind::List { .. }));
    let item = |i| ctx.ancestor(i, |k| matches!(k, BlockKind::ListItem { .. }));
    if list(a).is_some() && list(b).is_some() && item(a) != item(b) {
        return "\n";
    }
    "\n\n"
}

fn visible(ctx: &Ctx<'_>, tokens: &[InlineToken], range: &Range<usize>, out: &mut String) {
    for t in tokens {
        if t.raw.end <= range.start || t.raw.start >= range.end {
            continue;
        }
        match &t.kind {
            InlineKind::Text | InlineKind::Autolink { .. } => {
                out.push_str(ctx.slice(clip(&t.raw, range)));
            }
            InlineKind::Escape | InlineKind::Code | InlineKind::InlineMath { .. } => {
                out.push_str(ctx.slice(clip(&t.content, range)));
            }
            InlineKind::Entity { decoded } => out.push_str(decoded),
            InlineKind::SoftBreak | InlineKind::HardBreak => out.push('\n'),
            InlineKind::Emoji { glyph, .. } => out.push_str(glyph),
            InlineKind::FootnoteRef { label } => out.push_str(label),
            InlineKind::InlineHtml | InlineKind::HtmlComment => {}
            _ => visible(ctx, &t.children, range, out),
        }
    }
}
