//! Inline formatting commands (`docs/design/editing.md#inline-formatting-commands`).

use super::{Ctx, Plan};
use crate::document::{Document, FormatIntent};
use crate::model::{Selection, TextEdit};
use sumi_syntax::{BlockKind, InlineKind, InlineToken, ParseOptions};

/// Formats toggled by Bold, Italic, … commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InlineFormat {
    /// `**`
    Bold,
    /// `*`
    Italic,
    /// `~~`
    Strikethrough,
    /// Backticks.
    Code,
    /// `==`
    Highlight,
    /// `~`
    Subscript,
    /// `^`
    Superscript,
    /// `<u>…</u>`
    Underline,
    /// `$…$`, or `\(…\)` while only LaTeX delimiters are enabled.
    Math,
    /// `<!-- … -->`
    Comment,
}

impl InlineFormat {
    /// Delimiters for new markup (`docs/design/document.md#inline-markup`).
    #[must_use]
    pub fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            Self::Bold => ("**", "**"),
            Self::Italic => ("*", "*"),
            Self::Strikethrough => ("~~", "~~"),
            Self::Code => ("`", "`"),
            Self::Highlight => ("==", "=="),
            Self::Subscript => ("~", "~"),
            Self::Superscript => ("^", "^"),
            Self::Underline => ("<u>", "</u>"),
            Self::Math => ("$", "$"),
            Self::Comment => ("<!-- ", " -->"),
        }
    }

    /// Delimiters able to wrap `content` that the active dialect recognizes:
    /// inline math is written as `\(…\)` while `$…$` is switched off.
    #[must_use]
    pub fn delimiters_in(self, content: &str, opts: &ParseOptions) -> (String, String) {
        if self == Self::Math && !opts.inline_math && opts.latex_delimiters {
            return ("\\(".to_owned(), "\\)".to_owned());
        }
        self.delimiters_for(content)
    }

    /// Whether wrapping `content` would end the markup early.
    fn cannot_wrap(self, content: &str) -> bool {
        match self {
            Self::Math => content.contains('$') || content.contains("\\)"),
            Self::Comment => content.contains("-->") || content.starts_with("->"),
            _ => false,
        }
    }

    /// Delimiters able to wrap `content` safely (code uses a longer backtick run).
    #[must_use]
    pub fn delimiters_for(self, content: &str) -> (String, String) {
        if self == Self::Code {
            let mut longest = 0;
            let mut run = 0;
            for c in content.chars() {
                if c == '`' {
                    run += 1;
                    longest = longest.max(run);
                } else {
                    run = 0;
                }
            }
            let ticks = "`".repeat(longest + 1);
            let pad = if content.starts_with('`') || content.ends_with('`') {
                " "
            } else {
                ""
            };
            return (format!("{ticks}{pad}"), format!("{pad}{ticks}"));
        }
        let (o, c) = self.delimiters();
        (o.to_owned(), c.to_owned())
    }

    fn matches(self, kind: &InlineKind) -> bool {
        matches!(
            (self, kind),
            (Self::Bold, InlineKind::Strong)
                | (Self::Italic, InlineKind::Emphasis)
                | (Self::Strikethrough, InlineKind::Strikethrough)
                | (Self::Code, InlineKind::Code)
                | (Self::Highlight, InlineKind::Highlight)
                | (Self::Subscript, InlineKind::Subscript)
                | (Self::Superscript, InlineKind::Superscript)
                | (Self::Underline, InlineKind::Underline)
                | (Self::Math, InlineKind::InlineMath { .. })
                | (Self::Comment, InlineKind::HtmlComment)
        )
    }
}

/// Empty selection: set or cancel a zero-length intent. No text, history or dirty change.
pub(crate) fn toggle_intent(doc: &mut Document, format: InlineFormat) {
    let at = doc.selection().focus;
    let same = doc
        .intent
        .is_some_and(|i| i.at == at && i.format == format && i.revision == doc.revision());
    doc.intent = if same {
        None
    } else {
        Some(FormatIntent {
            at,
            revision: doc.revision(),
            format,
        })
    };
}

fn find_innermost<'t>(
    tokens: &'t [InlineToken],
    range: &std::ops::Range<usize>,
    format: InlineFormat,
) -> Option<&'t InlineToken> {
    for t in tokens {
        let covers_content = t.content.start <= range.start && range.end <= t.content.end;
        let covers_raw = t.raw.start <= range.start && range.end <= t.raw.end;
        if covers_raw {
            if let Some(inner) = find_innermost(&t.children, range, format) {
                return Some(inner);
            }
            if format.matches(&t.kind)
                && (covers_content || (range.start == t.raw.start && range.end == t.raw.end))
            {
                return Some(t);
            }
        }
    }
    None
}

fn collect_inside<'t>(
    tokens: &'t [InlineToken],
    range: &std::ops::Range<usize>,
    format: InlineFormat,
    out: &mut Vec<&'t InlineToken>,
) {
    for t in tokens {
        if format.matches(&t.kind) && range.start <= t.raw.start && t.raw.end <= range.end {
            out.push(t);
        } else {
            collect_inside(&t.children, range, format, out);
        }
    }
}

/// Text leaves intersecting `range`, with the intersected sub-range.
fn leaves_in(
    doc: &Document,
    range: &std::ops::Range<usize>,
) -> Vec<(usize, std::ops::Range<usize>)> {
    let tree = doc.tree();
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, b)| b.kind.has_inline_content())
        .filter_map(|(i, b)| {
            let c = b.content_range();
            let s = range.start.max(c.start);
            let e = range.end.min(c.end);
            (s < e || (range.is_empty() && c.contains(&range.start))).then_some((i, s..e))
        })
        .collect()
}

/// Inline tokens of `leaf`; a comment token's content excludes `<!--`/`-->`
/// and one padding space on each side.
fn tokens(ctx: &Ctx<'_>, leaf: usize) -> Vec<InlineToken> {
    fn trim(ctx: &Ctx<'_>, tokens: &mut [InlineToken]) {
        for t in tokens {
            if t.kind == InlineKind::HtmlComment {
                t.content = comment_content(ctx.slice(t.raw.clone()), t.raw.start);
            }
            trim(ctx, &mut t.children);
        }
    }
    let mut toks = ctx.inlines(leaf);
    trim(ctx, &mut toks);
    toks
}

/// Content range of the comment `source` starting at scalar `start`.
fn comment_content(source: &str, start: usize) -> std::ops::Range<usize> {
    let n = source.chars().count();
    if n < 7 {
        return start + n..start + n;
    }
    let inner: Vec<char> = source.chars().skip(4).take(n - 7).collect();
    let mut r = start + 4..start + n - 3;
    if inner.first() == Some(&' ') {
        r.start += 1;
    }
    if inner.len() > 1 && inner.last() == Some(&' ') {
        r.end -= 1;
    }
    r
}

/// Comments opening a line form an HTML block without inline tokens: removes
/// the comment around the selection there.
pub(crate) fn uncomment_block(doc: &Document) -> Option<Plan> {
    let sel = doc.selection();
    let range = sel.ordered();
    let ctx = Ctx::new(doc);
    let block = ctx.block(ctx.leaf_at(range.start)?);
    if block.kind != BlockKind::HtmlBlock {
        return None;
    }
    let source = ctx.slice(block.range.clone());
    let mut from = 0;
    while let Some(open) = source[from..].find("<!--").map(|i| from + i) {
        let close = source[open + 4..].find("-->").map(|i| open + 4 + i + 3)?;
        let start = block.range.start + source[..open].chars().count();
        let raw = start..start + source[open..close].chars().count();
        if raw.start <= range.start && range.end <= raw.end {
            let content = comment_content(&source[open..close], start);
            let edits = vec![
                TextEdit::delete(raw.start..content.start),
                TextEdit::delete(content.end..raw.end),
            ];
            let s = sel.mapped(&edits);
            return Some(Plan::edit(edits, Selection::range(s.anchor, s.focus)));
        }
        from = close;
    }
    None
}

/// Toggle `format` on a non-empty selection.
pub(crate) fn toggle(doc: &Document, format: InlineFormat) -> Plan {
    let sel = doc.selection();
    let mut range = sel.ordered();
    let ctx = Ctx::new(doc);
    let opts = &doc.settings().parse;
    if format == InlineFormat::Math {
        // `$ x $` is not a formula: outer spaces stay outside.
        let content = ctx.slice(range.clone());
        let lead = content.len() - content.trim_start().len();
        range.start += content[..lead].chars().count();
        range.end = range.start + content.trim().chars().count();
    }
    let leaves = leaves_in(doc, &range);
    if leaves.is_empty() {
        return Plan::Noop;
    }
    // Remove the layer only if every selected leaf range already has it.
    let all_styled = leaves.iter().all(|(leaf, r)| {
        let toks = tokens(&ctx, *leaf);
        find_innermost(&toks, r, format).is_some()
    });
    let mut edits: Vec<TextEdit> = Vec::new();
    for (leaf, r) in &leaves {
        let toks = tokens(&ctx, *leaf);
        if all_styled {
            let Some(t) = find_innermost(&toks, r, format) else {
                continue;
            };
            let r = if r.start <= t.raw.start && r.end >= t.raw.end {
                t.content.clone()
            } else {
                r.clone()
            };
            let open = ctx.slice(t.raw.start..t.content.start).to_owned();
            let close = ctx.slice(t.content.end..t.raw.end).to_owned();
            if r.start <= t.content.start {
                edits.push(TextEdit::delete(t.raw.start..t.content.start));
            } else {
                edits.push(TextEdit::insert(r.start, close.clone()));
            }
            if r.end >= t.content.end {
                edits.push(TextEdit::delete(t.content.end..t.raw.end));
            } else {
                edits.push(TextEdit::insert(r.end, open));
            }
        } else {
            // Never split atomic objects: widen the range over them.
            let mut r = r.clone();
            widen_over_atomic(&toks, &mut r);
            let mut inner = Vec::new();
            collect_inside(&toks, &r, format, &mut inner);
            for t in &inner {
                edits.push(TextEdit::delete(t.raw.start..t.content.start));
                edits.push(TextEdit::delete(t.content.end..t.raw.end));
            }
            let content = ctx.slice(r.clone());
            if content.is_empty() || (inner.is_empty() && format.cannot_wrap(content)) {
                continue;
            }
            let (open, close) = format.delimiters_in(content, opts);
            edits.push(TextEdit::insert(r.start, open));
            edits.push(TextEdit::insert(r.end, close));
        }
    }
    if edits.is_empty() {
        return Plan::Noop;
    }
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    // Map the selection so it keeps covering the same visible text and direction.
    let anchor_is_start = !sel.is_backward();
    let start = map_inner(range.start, &edits, true);
    let end = map_inner(range.end, &edits, false);
    let selection = if anchor_is_start {
        Selection::range(start, end)
    } else {
        Selection::range(end, start)
    };
    Plan::edit(edits, selection)
}

/// Maps a selection boundary so it stays inside the (new) delimiters.
fn map_inner(pos: usize, edits: &[TextEdit], is_start: bool) -> usize {
    let mut delta: isize = 0;
    for e in edits {
        let ins = e.text.chars().count() as isize;
        let del = e.range.len() as isize;
        let before = if is_start {
            e.range.end < pos || (e.range.end == pos && (e.range.start < pos || ins > 0))
        } else {
            e.range.end < pos || (e.range.end == pos && e.range.start < pos)
        };
        if before {
            delta += ins - del;
        } else if e.range.start < pos {
            return (e.range.start as isize + delta) as usize;
        }
    }
    (pos as isize + delta).max(0) as usize
}

fn widen_over_atomic(tokens: &[InlineToken], r: &mut std::ops::Range<usize>) {
    for t in tokens {
        if t.kind.is_atomic() || matches!(t.kind, InlineKind::Link { .. }) && false {
            if t.raw.start < r.start && r.start < t.raw.end {
                r.start = t.raw.start;
            }
            if t.raw.start < r.end && r.end < t.raw.end {
                r.end = t.raw.end;
            }
        }
        widen_over_atomic(&t.children, r);
    }
}

/// Clear formatting: drop format delimiters in the selection; links, images,
/// math and other objects are never truncated.
pub(crate) fn clear(doc: &Document) -> Plan {
    let sel = doc.selection();
    let range = sel.ordered();
    if range.is_empty() {
        return Plan::Noop;
    }
    let ctx = Ctx::new(doc);
    let mut edits = Vec::new();
    for (leaf, r) in leaves_in(doc, &range) {
        if !matches!(
            ctx.block(leaf).kind,
            BlockKind::Paragraph | BlockKind::Heading { .. } | BlockKind::TableCell { .. }
        ) {
            continue;
        }
        let toks = ctx.inlines(leaf);
        fn walk(toks: &[InlineToken], r: &std::ops::Range<usize>, edits: &mut Vec<TextEdit>) {
            for t in toks {
                if t.raw.end <= r.start || t.raw.start >= r.end {
                    continue;
                }
                if t.kind.is_format() && r.start <= t.raw.start && t.raw.end <= r.end {
                    edits.push(TextEdit::delete(t.raw.start..t.content.start));
                    edits.push(TextEdit::delete(t.content.end..t.raw.end));
                }
                if !t.kind.is_atomic() {
                    walk(&t.children, r, edits);
                }
            }
        }
        walk(&toks, &r, &mut edits);
    }
    if edits.is_empty() {
        return Plan::Noop;
    }
    edits.sort_by_key(|e| e.range.start);
    let selection = sel.mapped(&edits);
    Plan::edit(edits, Selection::range(selection.anchor, selection.focus))
}
