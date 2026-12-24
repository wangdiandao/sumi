//! Hyperlink and Insert Image
//! (`docs/design/rendering.md#links-navigation`).

use super::{Ctx, Plan};
use crate::document::Document;
use crate::model::{Selection, TextEdit};
use std::ops::Range;
use sumi_syntax::{BlockKind, InlineKind, InlineToken, LinkForm, normalize_label};

/// Inserts a link or image, or selects the target of the one at the caret.
pub(crate) fn run(doc: &Document, image: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let range = doc.selection().ordered();
    if doc.selection().block.is_some() {
        return Plan::Noop;
    }
    let mut tokens = Vec::new();
    if let Some(leaf) = ctx.leaf_at(range.start) {
        let block = ctx.block(leaf);
        // A selection across blocks cannot become link text.
        if range.end > block.range.end {
            return Plan::Noop;
        }
        if block.kind.has_inline_content() {
            tokens = ctx.inlines(leaf);
        } else if !matches!(block.kind, BlockKind::ListItem { .. }) {
            return Plan::Noop;
        }
    } else if ctx.slice(range.clone()).contains('\n') {
        return Plan::Noop;
    }
    if let Some(token) = target_at(&tokens, &range, image) {
        return match target_range(&ctx, token) {
            Some(r) => Plan::Select(Selection::range(r.start, r.end)),
            None => Plan::Noop,
        };
    }
    if inside_literal(&tokens, &range) || (!image && contains_link(&tokens, &range)) {
        return Plan::Noop;
    }
    let text = balanced(ctx.slice(range.clone()));
    let open = if image { "![" } else { "[" };
    let n = open.len() + text.chars().count();
    // Without visible text the caret goes there first, otherwise to the target.
    let caret = if range.is_empty() && !image {
        range.start + n
    } else {
        range.start + n + 2
    };
    let new = format!("{open}{text}]()");
    if range.is_empty() {
        return Plan::caret_edit(vec![TextEdit::insert(range.start, new)], caret);
    }
    Plan::caret_edit(vec![TextEdit::new(range, new)], caret)
}

/// The link (or image) token containing the whole selection.
pub(crate) fn target_at<'t>(
    tokens: &'t [InlineToken],
    range: &Range<usize>,
    image: bool,
) -> Option<&'t InlineToken> {
    tokens.iter().find_map(|t| {
        if t.raw.start > range.start || range.end > t.raw.end {
            return None;
        }
        // At a boundary the caret is still outside of the markup.
        let inside = !range.is_empty() || (t.raw.start < range.start && range.start < t.raw.end);
        let hit = match t.kind {
            InlineKind::Image { .. } => image,
            InlineKind::Link { .. } | InlineKind::Autolink { .. } => !image,
            _ => false,
        };
        if hit && inside {
            return Some(t);
        }
        target_at(&t.children, range, image)
    })
}

/// Source range of the destination of a link or image.
fn target_range(ctx: &Ctx<'_>, t: &InlineToken) -> Option<Range<usize>> {
    match &t.kind {
        InlineKind::Autolink { .. } => Some(t.raw.clone()),
        InlineKind::Link { form, .. } | InlineKind::Image { form, .. } => match form {
            LinkForm::Angle => Some(t.raw.start + 1..t.raw.end - 1),
            LinkForm::Inline => {
                let rest = ctx.slice(t.content.end..t.raw.end);
                let rest = rest.strip_prefix("](")?;
                let (start, len) = destination(rest);
                let start = t.content.end + 2 + start;
                Some(start..start + len)
            }
            LinkForm::Reference => {
                let tail = ctx.slice(t.content.end..t.raw.end);
                let label = tail
                    .strip_prefix("][")
                    .and_then(|l| l.strip_suffix(']'))
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| ctx.slice(t.content.clone()));
                definition_target(ctx, label)
            }
        },
        _ => None,
    }
}

/// Offset and length (scalars) of the destination in `dest "title")`.
fn destination(rest: &str) -> (usize, usize) {
    let chars: Vec<char> = rest.chars().collect();
    let mut i = 0;
    while chars.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    if chars.get(i) == Some(&'<') {
        let start = i + 1;
        let mut j = start;
        while j < chars.len() && chars[j] != '>' {
            j += if chars[j] == '\\' { 2 } else { 1 };
        }
        return (start, j.min(chars.len()) - start);
    }
    let start = i;
    let mut depth = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            '\\' => i += 1,
            '(' => depth += 1,
            ')' if depth == 0 => break,
            ')' => depth -= 1,
            c if c.is_whitespace() => break,
            _ => {}
        }
        i += 1;
    }
    (start, i.min(chars.len()) - start)
}

fn definition_target(ctx: &Ctx<'_>, label: &str) -> Option<Range<usize>> {
    let wanted = normalize_label(label);
    ctx.doc.tree().blocks().iter().find_map(|b| {
        if b.kind != BlockKind::LinkRefDef {
            return None;
        }
        let source = ctx.slice(b.range.clone());
        let open = source.find('[')?;
        let close = source.find("]:")?;
        if normalize_label(source.get(open + 1..close)?) != wanted {
            return None;
        }
        let at = b.range.start + source[..close + 2].chars().count();
        let (start, len) = destination(&source[close + 2..]);
        Some(at + start..at + start + len)
    })
}

/// Whether a selection edge lies inside a code span, formula or HTML tag.
fn inside_literal(tokens: &[InlineToken], range: &Range<usize>) -> bool {
    tokens.iter().any(|t| {
        let literal = matches!(
            t.kind,
            InlineKind::Code
                | InlineKind::InlineMath { .. }
                | InlineKind::InlineHtml
                | InlineKind::HtmlComment
        );
        let cuts = |p: usize| t.raw.start < p && p < t.raw.end;
        (literal && (cuts(range.start) || cuts(range.end))) || inside_literal(&t.children, range)
    })
}

fn contains_link(tokens: &[InlineToken], range: &Range<usize>) -> bool {
    tokens.iter().any(|t| {
        let hit = t.raw.start < range.end && range.start < t.raw.end;
        hit && (matches!(t.kind, InlineKind::Link { .. }) || contains_link(&t.children, range))
    })
}

/// Escapes the brackets of `text` when they do not balance.
fn balanced(text: &str) -> String {
    let mut depth = 0i32;
    let mut escaped = false;
    let mut ok = true;
    for c in text.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                ok &= depth >= 0;
            }
            _ => {}
        }
    }
    if ok && depth == 0 {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut escaped = false;
    for c in text.chars() {
        if !escaped && matches!(c, '[' | ']') {
            out.push('\\');
        }
        escaped = !escaped && c == '\\';
        out.push(c);
    }
    out
}
