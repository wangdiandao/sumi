//! Paragraph-menu commands: headings, quotes, lists, tasks, inserts and
//! selection helpers (`docs/design/settings.md#menu-structure-windows-linux`).

use super::{Ctx, Plan, block_selection_range};
use crate::document::Document;
use crate::model::{Selection, TextEdit};
use crate::settings::HeadingStyle;
use sumi_syntax::{BlockKind, CalloutKind, InlineToken};

/// Block-level commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockCommand {
    /// Heading 1–6, or 0 for paragraph.
    SetHeading(u8),
    /// Raise heading level (H3 → H2).
    PromoteHeading,
    /// Lower heading level (H2 → H3).
    DemoteHeading,
    /// Toggle block quote.
    ToggleQuote,
    /// Toggle ordered / unordered list.
    ToggleList {
        /// Ordered.
        ordered: bool,
    },
    /// Toggle task list.
    ToggleTaskList,
    /// Insert a code fence.
    InsertCodeBlock,
    /// Insert a math block.
    InsertMathBlock,
    /// Insert a thematic break.
    InsertHorizontalRule,
    /// Insert `[TOC]`.
    InsertToc,
    /// Insert YAML front matter.
    InsertFrontMatter,
    /// Insert a callout.
    InsertCallout(CalloutKind),
    /// Insert a footnote reference and definition.
    InsertFootnote,
    /// Insert a link reference definition.
    InsertLinkReference,
    /// Insert an empty paragraph above the current block.
    InsertParagraphAbove,
    /// Insert an empty paragraph below the current block.
    InsertParagraphBelow,
}

pub(crate) fn run(doc: &Document, cmd: &BlockCommand) -> Plan {
    match cmd {
        BlockCommand::SetHeading(level) => set_heading(doc, *level),
        BlockCommand::PromoteHeading => shift_heading(doc, -1),
        BlockCommand::DemoteHeading => shift_heading(doc, 1),
        BlockCommand::ToggleQuote => toggle_quote(doc),
        BlockCommand::ToggleList { ordered } => toggle_list(doc, Some(*ordered)),
        BlockCommand::ToggleTaskList => toggle_list(doc, None),
        BlockCommand::InsertCodeBlock => insert_block(doc, "```\n", "\n```"),
        BlockCommand::InsertMathBlock => insert_block(doc, "$$\n", "\n$$"),
        BlockCommand::InsertHorizontalRule => insert_block(doc, "", "---"),
        BlockCommand::InsertToc => insert_block(doc, "[TOC]", ""),
        BlockCommand::InsertFrontMatter => insert_front_matter(doc),
        BlockCommand::InsertCallout(kind) => {
            let head = format!("> [!{}]\n> ", kind.word());
            insert_block(doc, &head, "")
        }
        BlockCommand::InsertFootnote => insert_footnote(doc),
        BlockCommand::InsertLinkReference => insert_block(doc, "[", "]: "),
        BlockCommand::InsertParagraphAbove => insert_paragraph(doc, true),
        BlockCommand::InsertParagraphBelow => insert_paragraph(doc, false),
    }
}

/// Current leaf, or `None` on a blank line.
fn current_leaf(doc: &Document) -> Option<usize> {
    Ctx::new(doc).leaf_at(doc.selection().focus)
}

fn heading_marker(level: u8) -> String {
    format!("{} ", "#".repeat(level as usize))
}

fn set_heading(doc: &Document, level: u8) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let text = ctx.text();
    let Some(leaf) = current_leaf(doc) else {
        if level == 0 {
            return Plan::Noop;
        }
        let m = heading_marker(level);
        return Plan::caret_edit(vec![TextEdit::insert(p, m.clone())], p + m.chars().count());
    };
    let b = ctx.block(leaf);
    match b.kind {
        BlockKind::Heading { level: cur, setext } => {
            if cur == level {
                return Plan::Noop;
            }
            let content = b.content_range();
            if setext {
                if level == 1 || level == 2 {
                    let ch = if level == 1 { "=" } else { "-" };
                    let under = ch.repeat(b.closing.len().max(3));
                    return Plan::edit(
                        vec![TextEdit::new(b.closing.clone(), under)],
                        doc.selection(),
                    );
                }
                let mut edits = vec![TextEdit::delete(content.end..b.closing.end)];
                if level > 0 {
                    edits.push(TextEdit::insert(content.start, heading_marker(level)));
                }
                let add = if level > 0 { level as usize + 1 } else { 0 };
                return Plan::caret_edit(edits, (p + add).min(content.end + add));
            }
            let new_marker = if level == 0 {
                String::new()
            } else {
                heading_marker(level)
            };
            let mut edits = vec![TextEdit::new(b.marker.clone(), new_marker.clone())];
            if level == 0 && b.closing.start < b.closing.end {
                edits.push(TextEdit::delete(content.end..b.closing.end));
            }
            let delta = new_marker.chars().count() as isize - b.marker.len() as isize;
            let caret = (p.max(content.start) as isize + delta).max(0) as usize;
            Plan::caret_edit(edits, caret)
        }
        BlockKind::Paragraph if level > 0 => {
            // The caret's line becomes the heading (ATX interrupts paragraphs).
            let ls = text.line_start(p).max(b.content_range().start);
            let line_start = b
                .lines
                .iter()
                .find(|l| l.start <= p && p <= l.end)
                .map_or(ls, |l| l.start);
            let line = b
                .lines
                .iter()
                .find(|l| l.start == line_start)
                .cloned()
                .unwrap_or(line_start..line_start);
            let style = doc.settings().heading_style;
            match style {
                HeadingStyle::Setext | HeadingStyle::SetextVariable
                    if level <= 2 && b.lines.len() == 1 =>
                {
                    let ch = if level == 1 { '=' } else { '-' };
                    let width = if style == HeadingStyle::SetextVariable {
                        ctx.slice(line.clone()).chars().count().max(3)
                    } else {
                        3
                    };
                    let prefix = ctx.leaf_prefix(leaf);
                    let under: String = std::iter::repeat_n(ch, width).collect();
                    Plan::edit(
                        vec![TextEdit::insert(line.end, format!("\n{prefix}{under}"))],
                        doc.selection(),
                    )
                }
                HeadingStyle::AtxClosed => {
                    let m = heading_marker(level);
                    let close = format!(" {}", "#".repeat(level as usize));
                    let n = m.chars().count();
                    Plan::caret_edit(
                        vec![
                            TextEdit::insert(line.start, m),
                            TextEdit::insert(line.end, close),
                        ],
                        p + n,
                    )
                }
                _ => {
                    let m = heading_marker(level);
                    let n = m.chars().count();
                    Plan::caret_edit(vec![TextEdit::insert(line.start, m)], p + n)
                }
            }
        }
        _ => Plan::Noop,
    }
}

fn shift_heading(doc: &Document, delta: i8) -> Plan {
    let ctx = Ctx::new(doc);
    let Some(leaf) = current_leaf(doc) else {
        return Plan::Noop;
    };
    match ctx.block(leaf).kind {
        BlockKind::Heading { level, .. } => {
            let new = level as i8 + delta;
            let new = if new > 6 { 0 } else { new.max(1) as u8 };
            set_heading(doc, new)
        }
        BlockKind::Paragraph if delta < 0 => set_heading(doc, 6),
        _ => Plan::Noop,
    }
}

/// Lines (line starts) covering block `idx`.
fn block_lines(doc: &Document, idx: usize) -> Vec<usize> {
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let b = ctx.block(idx);
    let mut out = Vec::new();
    let mut ls = text.line_start(b.range.start);
    let end = b.range.end;
    loop {
        out.push(ls);
        let le = text.line_end(ls);
        if le >= end || le >= text.len() {
            break;
        }
        ls = le + 1;
    }
    out
}

fn toggle_quote(doc: &Document) -> Plan {
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let p = doc.selection().focus;
    let Some(leaf) = current_leaf(doc) else {
        return Plan::caret_edit(vec![TextEdit::insert(p, "> ")], p + 2);
    };
    if let Some(q) = ctx.ancestor(leaf, |k| {
        matches!(k, BlockKind::BlockQuote | BlockKind::Callout(_))
    }) {
        // Remove one quote level from every line of the quote.
        let col = ctx.block(q).range.start - text.line_start(ctx.block(q).range.start);
        let mut edits = Vec::new();
        for ls in block_lines(doc, q) {
            let le = text.line_end(ls);
            let line = text.slice(ls..le);
            let after_prefix: String = line.chars().skip(col).collect();
            if after_prefix.starts_with('>') {
                let n = 1 + usize::from(after_prefix[1..].starts_with(' '));
                edits.push(TextEdit::delete(ls + col..ls + col + n));
            }
        }
        let sel = doc.selection().mapped(&edits);
        return Plan::edit(edits, Selection::caret(sel.focus));
    }
    // Quote the top-most block containing the caret within its container.
    let target = ctx
        .chain(leaf)
        .into_iter()
        .find(|&c| {
            !matches!(
                ctx.block(c).kind,
                BlockKind::List { .. } | BlockKind::ListItem { .. }
            )
        })
        .unwrap_or(leaf);
    let col = ctx.block(target).range.start - text.line_start(ctx.block(target).range.start);
    let edits: Vec<TextEdit> = block_lines(doc, target)
        .into_iter()
        .map(|ls| TextEdit::insert(ls + col.min(text.line_end(ls) - ls), "> "))
        .collect();
    let sel = doc.selection().mapped(&edits);
    Plan::edit(edits, Selection::caret(sel.focus))
}

/// `ordered`: `Some(true/false)` for ordered/bullet lists, `None` for task lists.
fn toggle_list(doc: &Document, ordered: Option<bool>) -> Plan {
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let p = doc.selection().focus;
    let bullet = doc.settings().bullet;
    let Some(leaf) = current_leaf(doc) else {
        let m = match ordered {
            Some(true) => "1. ".to_owned(),
            Some(false) => format!("{bullet} "),
            None => format!("{bullet} [ ] "),
        };
        return Plan::caret_edit(vec![TextEdit::insert(p, m.clone())], p + m.chars().count());
    };
    if let Some(item) = ctx.ancestor(leaf, |k| matches!(k, BlockKind::ListItem { .. })) {
        let Some(list) = ctx.block(item).parent else {
            return Plan::Noop;
        };
        let BlockKind::List {
            ordered: is_ordered,
            ..
        } = ctx.block(list).kind
        else {
            return Plan::Noop;
        };
        let items = ctx.block(list).children.clone();
        let all_tasks = items
            .iter()
            .all(|&i| matches!(ctx.block(i).kind, BlockKind::ListItem { task: Some(_) }));
        let mut edits = Vec::new();
        match ordered {
            None => {
                for (n, &i) in items.iter().enumerate() {
                    let ib = ctx.block(i);
                    if all_tasks {
                        let mut end = ib.aux.end;
                        if text.char_at(end) == Some(' ') {
                            end += 1;
                        }
                        edits.push(TextEdit::delete(ib.aux.start..end));
                    } else if !matches!(ib.kind, BlockKind::ListItem { task: Some(_) }) {
                        edits.push(TextEdit::insert(ib.marker.end, "[ ] "));
                    }
                    let _ = n;
                }
            }
            Some(want) if want == is_ordered && !all_tasks => {
                // Same list type: remove the list (items become paragraphs).
                for &i in &items {
                    let ib = ctx.block(i);
                    let mut end = ib.marker.end;
                    if matches!(ib.kind, BlockKind::ListItem { task: Some(_) }) {
                        end = ib.aux.end + usize::from(text.char_at(ib.aux.end) == Some(' '));
                    }
                    edits.push(TextEdit::delete(ib.marker.start..end));
                }
            }
            Some(want) => {
                for (n, &i) in items.iter().enumerate() {
                    let ib = ctx.block(i);
                    let m = if want {
                        format!("{}. ", n + 1)
                    } else {
                        format!("{bullet} ")
                    };
                    let mut end = ib.marker.end;
                    if want == is_ordered && all_tasks {
                        end = ib.aux.end + usize::from(text.char_at(ib.aux.end) == Some(' '));
                    }
                    edits.push(TextEdit::new(ib.marker.start..end, m));
                }
            }
        }
        let sel = doc.selection().mapped(&edits);
        return Plan::edit(edits, Selection::caret(sel.focus));
    }
    let b = ctx.block(leaf);
    if !matches!(b.kind, BlockKind::Paragraph | BlockKind::Heading { .. }) {
        return Plan::Noop;
    }
    let m = match ordered {
        Some(true) => "1. ".to_owned(),
        Some(false) => format!("{bullet} "),
        None => format!("{bullet} [ ] "),
    };
    let indent = " ".repeat(
        m.chars()
            .count()
            .min(if ordered == Some(true) { 3 } else { 2 }),
    );
    let col = b.range.start - text.line_start(b.range.start);
    let mut edits = Vec::new();
    for (i, ls) in block_lines(doc, leaf).into_iter().enumerate() {
        let at = ls + col.min(text.line_end(ls) - ls);
        edits.push(TextEdit::insert(
            at,
            if i == 0 { m.clone() } else { indent.clone() },
        ));
    }
    let sel = doc.selection().mapped(&edits);
    Plan::edit(edits, Selection::caret(sel.focus))
}

/// Inserts `head`+`tail` as a new block after the current one; caret between.
fn insert_block(doc: &Document, head: &str, tail: &str) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let text = ctx.text();
    let (at, prefix, needs_sep_before) = match current_leaf(doc) {
        Some(leaf) => {
            let b = ctx.block(leaf);
            let empty_para = matches!(b.kind, BlockKind::Paragraph) && b.content_range().is_empty();
            (b.range.end, ctx.leaf_prefix(leaf), !empty_para)
        }
        None => (p, String::new(), false),
    };
    let head = head.replace('\n', &format!("\n{prefix}"));
    let tail = tail.replace('\n', &format!("\n{prefix}"));
    let before = if needs_sep_before {
        Ctx::paragraph_sep(&prefix)
    } else {
        String::new()
    };
    let after_needed =
        at < text.len() && text.char_at(at) == Some('\n') && text.char_at(at + 1) != Some('\n');
    let after = if after_needed {
        format!("\n{}", prefix.trim_end())
    } else {
        String::new()
    };
    let caret = at + before.chars().count() + head.chars().count();
    Plan::caret_edit(
        vec![TextEdit::insert(at, format!("{before}{head}{tail}{after}"))],
        caret,
    )
}

fn insert_front_matter(doc: &Document) -> Plan {
    let tree = doc.tree();
    if tree
        .roots()
        .first()
        .is_some_and(|&r| matches!(tree.block(r).kind, BlockKind::FrontMatter))
    {
        let r = tree.roots()[0];
        let start = tree.block(r).marker.end + 1;
        return Plan::Select(Selection::caret(start.min(doc.len())));
    }
    let sep = if doc.is_empty() { "" } else { "\n" };
    Plan::caret_edit(vec![TextEdit::insert(0, format!("---\n\n---\n{sep}"))], 4)
}

fn insert_footnote(doc: &Document) -> Plan {
    let text = doc.text();
    let mut n = 1;
    while text.contains(&format!("[^{n}]")) {
        n += 1;
    }
    let p = doc.selection().focus;
    let reference = format!("[^{n}]");
    let tail_sep = if text.is_empty() || text.ends_with("\n\n") {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let def = format!("{tail_sep}[^{n}]: ");
    let end = doc.len();
    let shift = reference.chars().count();
    let caret = end + shift + def.chars().count();
    if p == end {
        return Plan::caret_edit(
            vec![TextEdit::insert(p, format!("{reference}{def}"))],
            caret,
        );
    }
    Plan::caret_edit(
        vec![TextEdit::insert(p, reference), TextEdit::insert(end, def)],
        caret,
    )
}

fn insert_paragraph(doc: &Document, above: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let Some(leaf) = current_leaf(doc) else {
        return Plan::caret_edit(
            vec![TextEdit::insert(p, "\n\n")],
            if above { p } else { p + 2 },
        );
    };
    // Use the outermost block that is not a list/table structure child.
    let target = ctx
        .chain(leaf)
        .into_iter()
        .rev()
        .find(|&c| {
            !matches!(
                ctx.block(c).kind,
                BlockKind::TableCell { .. } | BlockKind::TableRow { .. }
            )
        })
        .unwrap_or(leaf);
    let target = ctx
        .ancestor(target, |k| matches!(k, BlockKind::Table { .. }))
        .unwrap_or(target);
    let b = ctx.block(target);
    let prefix = ctx.leaf_prefix(target);
    let sep = Ctx::paragraph_sep(&prefix);
    if above {
        let at = b.range.start;
        Plan::caret_edit(vec![TextEdit::insert(at, sep)], at)
    } else {
        let at = b.range.end;
        let n = sep.chars().count();
        Plan::caret_edit(vec![TextEdit::insert(at, sep)], at + n)
    }
}

/// Toggles the checkbox of the task item containing `offset` (V20).
pub(crate) fn toggle_task(doc: &Document, offset: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let path = ctx.path(offset);
    let Some(&item) = path
        .iter()
        .rev()
        .find(|&&i| matches!(ctx.block(i).kind, BlockKind::ListItem { task: Some(_) }))
    else {
        return Plan::Noop;
    };
    let b = ctx.block(item);
    let BlockKind::ListItem {
        task: Some(checked),
    } = b.kind
    else {
        return Plan::Noop;
    };
    let new = if checked { "[ ]" } else { "[x]" };
    Plan::edit(vec![TextEdit::new(b.aux.clone(), new)], doc.selection())
}

pub(crate) fn select_word(doc: &Document) -> Plan {
    let text = doc.indexed();
    let p = doc.selection().focus;
    let ls = text.line_start(p);
    let le = text.line_end(p);
    let r = sumi_text::word_range_at(text.slice(ls..le), p - ls);
    Plan::Select(Selection::range(ls + r.start, ls + r.end))
}

pub(crate) fn select_line(doc: &Document) -> Plan {
    let text = doc.indexed();
    let p = doc.selection().focus;
    let ctx = Ctx::new(doc);
    // Exclude container prefixes and leaf markers from the visual line.
    if let Some(leaf) = ctx.leaf_at(p) {
        if let Some(l) = ctx
            .block(leaf)
            .lines
            .iter()
            .find(|l| l.start <= p && p <= l.end)
        {
            return Plan::Select(Selection::range(l.start, l.end));
        }
    }
    Plan::Select(Selection::range(text.line_start(p), text.line_end(p)))
}

pub(crate) fn select_block(doc: &Document) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let Some(leaf) = ctx.leaf_at(p) else {
        return Plan::Noop;
    };
    let b = ctx.block(leaf);
    if b.kind.has_inline_content() || b.kind.is_literal() {
        let r = b.content_range();
        return Plan::Select(Selection::range(r.start, r.end));
    }
    Plan::Select(Selection::whole_block(b.id, b.range.clone()))
}

pub(crate) fn select_style_range(doc: &Document) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let Some(leaf) = ctx.leaf_at(p) else {
        return Plan::Noop;
    };
    fn innermost(toks: &[InlineToken], p: usize) -> Option<&InlineToken> {
        for t in toks {
            if t.raw.start <= p && p <= t.raw.end {
                if let Some(inner) = innermost(&t.children, p) {
                    if inner.kind.is_format()
                        || matches!(inner.kind, sumi_syntax::InlineKind::Link { .. })
                    {
                        return Some(inner);
                    }
                }
                if t.kind.is_format() || matches!(t.kind, sumi_syntax::InlineKind::Link { .. }) {
                    return Some(t);
                }
            }
        }
        None
    }
    let toks = ctx.inlines(leaf);
    match innermost(&toks, p) {
        Some(t) => Plan::Select(Selection::range(t.content.start, t.content.end)),
        None => select_block(doc),
    }
}

pub(crate) fn delete_block(doc: &Document) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let Some(leaf) = ctx.leaf_at(p) else {
        return Plan::Noop;
    };
    let target = ctx
        .ancestor(leaf, |k| matches!(k, BlockKind::Table { .. }))
        .unwrap_or(leaf);
    let b = ctx.block(target);
    let mut scratch_sel = doc.clone();
    scratch_sel.set_selection(Selection::whole_block(b.id, b.range.clone()));
    let Some(range) = block_selection_range(&scratch_sel) else {
        return Plan::Noop;
    };
    Plan::caret_edit(
        vec![TextEdit::delete(range.clone())],
        range.start.min(doc.len()),
    )
}
