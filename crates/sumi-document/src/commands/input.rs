//! Typing, Enter, Backspace/Delete and Tab rules
//! (`docs/design/editing.md#enter-rules`, `#backspace-delete`, `#tab-indentation`,
//! `#auto-pairing-smart-punctuation`, `#interactive-syntax-conversion`).

use super::{Ctx, Plan, block_selection_range, is_text_leaf};
use crate::document::Document;
use crate::model::{MergeKind, Origin, Selection, TextEdit};
use sumi_syntax::BlockKind;
use sumi_text::{next_grapheme_boundary, prev_grapheme_boundary};

const OPENERS: [(char, char); 5] = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\'')];
const MD_OPENERS: [(char, char); 3] = [('*', '*'), ('_', '_'), ('`', '`')];

fn pair_for(doc: &Document, c: char) -> Option<char> {
    let s = doc.settings();
    if s.auto_pair_brackets {
        if let Some(&(_, close)) = OPENERS.iter().find(|(o, _)| *o == c) {
            return Some(close);
        }
    }
    if s.auto_pair_markdown {
        if let Some(&(_, close)) = MD_OPENERS.iter().find(|(o, _)| *o == c) {
            return Some(close);
        }
    }
    None
}

/// Whether the syntax context at `p` allows inserting a pair.
fn pair_allowed(doc: &Document, p: usize, open: char) -> bool {
    let text = doc.indexed();
    let next = text.char_at(p);
    let next_ok = match next {
        None | Some('\n') => true,
        Some(c) => c.is_whitespace() || ")]}>,.;:!?\"'".contains(c) && c != open,
    };
    if !next_ok {
        return false;
    }
    if matches!(open, '"' | '\'' | '*' | '_' | '`') {
        // Not inside a word (apostrophes, snake_case).
        if text.char_before(p).is_some_and(char::is_alphanumeric) {
            return false;
        }
    }
    true
}

/// TYPE: insert `s` at the selection. `interactive` enables auto-pairing and
/// smart punctuation (false for IME commits and programmatic input).
pub(crate) fn insert_text(doc: &Document, s: &str, interactive: bool) -> Plan {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    if s.is_empty() {
        return Plan::Noop;
    }
    let sel = doc.selection();
    let text = doc.indexed();
    let mut chars = s.chars();
    let single = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };

    if !sel.is_caret() {
        let range = block_selection_range(doc).unwrap_or_else(|| sel.ordered());
        // Wrap the selection with a pair.
        if interactive && sel.block.is_none() {
            if let Some(c) = single {
                if let Some(close) = pair_for(doc, c) {
                    let edits = vec![
                        TextEdit::insert(range.start, c.to_string()),
                        TextEdit::insert(range.end, close.to_string()),
                    ];
                    let (a, f) = if sel.is_backward() {
                        (range.end + 1, range.start + 1)
                    } else {
                        (range.start + 1, range.end + 1)
                    };
                    return Plan::edit(edits, Selection::range(a, f));
                }
            }
        }
        let n = s.chars().count();
        return Plan::caret_edit(vec![TextEdit::new(range.clone(), s)], range.start + n);
    }

    let p = sel.focus;
    // Pending zero-length format intent.
    if let Some(intent) = doc.intent {
        if intent.at == p && intent.revision == doc.revision() {
            let (open, close) = intent.format.delimiters_for(&s);
            let n = s.chars().count();
            let caret = p + open.chars().count() + n;
            return Plan::Edit {
                edits: vec![TextEdit::insert(p, format!("{open}{s}{close}"))],
                selection: Selection::caret(caret),
                merge: None,
                origin: Origin::Typing,
            };
        }
    }
    if interactive {
        if let Some(c) = single {
            // Step over an auto-inserted closer.
            if doc.autopairs.contains(&p) && text.char_at(p) == Some(c) {
                return Plan::Select(Selection::caret(p + 1));
            }
            if let Some(close) = pair_for(doc, c) {
                if pair_allowed(doc, p, c) {
                    return Plan::Edit {
                        edits: vec![TextEdit::insert(p, format!("{c}{close}"))],
                        selection: Selection::caret(p + 1),
                        merge: None,
                        origin: Origin::Typing,
                    };
                }
            }
            if let Some(plan) = smart_punctuation(doc, p, c) {
                return plan;
            }
        }
    }
    let n = s.chars().count();
    Plan::Edit {
        edits: vec![TextEdit::insert(p, s.clone())],
        selection: Selection::caret(p + n),
        merge: (interactive && !s.contains('\n')).then_some(MergeKind::Insert),
        origin: Origin::Typing,
    }
}

/// Smart quotes / dashes at input time (`docs/design/editing.md#auto-pairing-smart-punctuation`).
fn smart_punctuation(doc: &Document, p: usize, c: char) -> Option<Plan> {
    let s = doc.settings();
    let text = doc.indexed();
    if s.smart_dashes && c == '-' && text.char_before(p) == Some('-') {
        // `--` → en dash, `---` → em dash.
        if text.char_before(p.saturating_sub(1)) == Some('-') && p >= 2 {
            return None;
        }
        return Some(Plan::caret_edit(vec![TextEdit::new(p - 1..p, "–")], p));
    }
    if s.smart_dashes && c == '-' && text.char_before(p) == Some('–') {
        return Some(Plan::caret_edit(vec![TextEdit::new(p - 1..p, "—")], p));
    }
    if s.smart_quotes && (c == '"' || c == '\'') {
        let opening = text
            .char_before(p)
            .is_none_or(|b| b.is_whitespace() || "([{".contains(b));
        let q = match (c, opening) {
            ('"', true) => '“',
            ('"', false) => '”',
            ('\'', true) => '‘',
            _ => '’',
        };
        return Some(Plan::caret_edit(
            vec![TextEdit::insert(p, q.to_string())],
            p + 1,
        ));
    }
    None
}

/// Plain-text paste: literal inside code/math/HTML, Markdown elsewhere; one
/// history unit; never auto-paired.
pub(crate) fn paste_text(doc: &Document, s: &str) -> Plan {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let sel = doc.selection();
    let range = block_selection_range(doc).unwrap_or_else(|| sel.ordered());
    let n = s.chars().count();
    Plan::Edit {
        edits: vec![TextEdit::new(range.clone(), s)],
        selection: Selection::caret(range.start + n),
        merge: None,
        origin: Origin::Paste,
    }
}

/// Leading whitespace of the line containing `p` after container prefixes.
fn code_line_indent(doc: &Document, p: usize, prefix_len: usize) -> String {
    let text = doc.indexed();
    let ls = text.line_start(p);
    let line = text.slice(ls..p);
    let rest: String = line.chars().skip(prefix_len).collect();
    rest.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// Enter / Shift+Enter at a caret.
pub(crate) fn enter(doc: &Document, shift: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let p = doc.selection().focus;
    if let Some(id) = doc.selection().block {
        // Whole-block selection (hr, image, …): add a paragraph after it.
        if let Some(idx) = doc.tree().index_of(id) {
            let b = ctx.block(idx);
            let prefix = ctx.leaf_prefix(idx);
            let sep = Ctx::paragraph_sep(&prefix);
            let at = b.range.end;
            return Plan::caret_edit(
                vec![TextEdit::insert(at, sep.clone())],
                at + sep.chars().count(),
            );
        }
    }
    let Some(leaf) = ctx.leaf_at(p) else {
        return enter_blank_line(doc, p, shift);
    };
    let b = ctx.block(leaf);
    match &b.kind {
        BlockKind::CodeFence {
            closed,
            fence,
            fence_len,
        } => {
            let prefix = ctx.leaf_prefix(leaf);
            let opening_line_end = text.line_end(b.range.start);
            if p >= opening_line_end.min(b.marker.end)
                && p <= opening_line_end
                && b.lines.is_empty()
                && !closed
            {
                // ```lang + Enter → create the code block.
                let fence_str: String = std::iter::repeat_n(*fence, *fence_len).collect();
                let ins = format!("\n{prefix}\n{prefix}{fence_str}");
                let caret = opening_line_end + 1 + prefix.chars().count();
                return Plan::caret_edit(vec![TextEdit::insert(opening_line_end, ins)], caret);
            }
            let indent = if shift || p <= opening_line_end {
                String::new()
            } else {
                code_line_indent(doc, p, prefix.chars().count())
            };
            let ins = format!("\n{prefix}{indent}");
            Plan::caret_edit(
                vec![TextEdit::insert(p, ins.clone())],
                p + ins.chars().count(),
            )
        }
        BlockKind::IndentedCode
        | BlockKind::MathBlock { .. }
        | BlockKind::HtmlBlock
        | BlockKind::FrontMatter => {
            let prefix = ctx.leaf_prefix(leaf);
            let ins = format!("\n{prefix}");
            Plan::caret_edit(
                vec![TextEdit::insert(p, ins.clone())],
                p + ins.chars().count(),
            )
        }
        BlockKind::TableCell { .. } => super::table::enter_in_cell(doc, leaf, shift),
        BlockKind::Heading { .. } => {
            let content = b.content_range();
            let prefix = ctx.leaf_prefix(leaf);
            let sep = Ctx::paragraph_sep(&prefix);
            let n = sep.chars().count();
            if p <= content.start && !content.is_empty() {
                let at = b.range.start;
                Plan::caret_edit(vec![TextEdit::insert(at, sep)], at)
            } else if p >= content.end {
                let at = b.range.end;
                Plan::caret_edit(vec![TextEdit::insert(at, sep)], at + n)
            } else if shift {
                Plan::Noop
            } else {
                Plan::caret_edit(vec![TextEdit::insert(p, sep)], p + n)
            }
        }
        BlockKind::ThematicBreak => {
            let line = ctx.slice(b.range.clone()).trim();
            if b.range.start == 0 && line == "---" && doc.settings().parse.front_matter {
                // First-line `---` + Enter → front matter with closing line.
                return Plan::caret_edit(
                    vec![TextEdit::insert(b.range.end, "\n\n---")],
                    b.range.end + 1,
                );
            }
            let prefix = ctx.leaf_prefix(leaf);
            let sep = Ctx::paragraph_sep(&prefix);
            let n = sep.chars().count();
            Plan::caret_edit(vec![TextEdit::insert(b.range.end, sep)], b.range.end + n)
        }
        BlockKind::Toc => {
            let prefix = ctx.leaf_prefix(leaf);
            let sep = Ctx::paragraph_sep(&prefix);
            let n = sep.chars().count();
            let line = b.marker.clone();
            let canonical = "[TOC]";
            let edits = vec![TextEdit::new(line.clone(), format!("{canonical}{sep}"))];
            Plan::caret_edit(edits, line.start + canonical.len() + n)
        }
        BlockKind::ListItem { task } => {
            // Item without content.
            enter_empty_item(doc, leaf, *task, shift)
        }
        BlockKind::Paragraph => enter_paragraph(doc, leaf, p, shift),
        _ => {
            let prefix = ctx.leaf_prefix(leaf);
            let sep = if shift {
                format!("\n{prefix}")
            } else {
                Ctx::paragraph_sep(&prefix)
            };
            let n = sep.chars().count();
            Plan::caret_edit(vec![TextEdit::insert(p, sep)], p + n)
        }
    }
}

fn enter_paragraph(doc: &Document, leaf: usize, p: usize, shift: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let b = ctx.block(leaf);
    let prefix = ctx.leaf_prefix(leaf);
    if shift {
        let ins = format!("\n{prefix}");
        return Plan::caret_edit(
            vec![TextEdit::insert(p, ins.clone())],
            p + ins.chars().count(),
        );
    }
    let content = b.content_range();
    // Interactive conversions on a single-line paragraph with the caret at its end.
    if b.lines.len() == 1 && p == content.end {
        let line = ctx.slice(content.clone()).trim_end();
        if line == "$$" || (line == "\\[" && doc.settings().parse.latex_delimiters) {
            let close = if line == "$$" { "$$" } else { "\\]" };
            let ins = format!("\n{prefix}\n{prefix}{close}");
            let caret = p + 1 + prefix.chars().count();
            return Plan::caret_edit(vec![TextEdit::insert(p, ins)], caret);
        }
        if doc.settings().parse.tables
            && line.starts_with('|')
            && line.ends_with('|')
            && line.len() > 1
        {
            let cols = split_header(line);
            if cols > 0 {
                let delim = format!("|{}", " --- |".repeat(cols));
                let row = format!("|{}", "  |".repeat(cols));
                let ins = format!("\n{prefix}{delim}\n{prefix}{row}");
                let row_start = p
                    + 1
                    + prefix.chars().count()
                    + delim.chars().count()
                    + 1
                    + prefix.chars().count();
                return Plan::caret_edit(vec![TextEdit::insert(p, ins)], row_start + 2);
            }
        }
    }
    // New list item when splitting the first paragraph of an item.
    if let Some(item) = b.parent {
        let ib = ctx.block(item);
        if let BlockKind::ListItem { task } = ib.kind {
            if ib.children.first() == Some(&leaf) {
                let list = ib.parent;
                let (lead, marker) = new_item_marker(doc, item, list, task);
                let loose = list.is_some_and(|l| {
                    matches!(ctx.block(l).kind, BlockKind::List { tight: false, .. })
                });
                let blank = if loose {
                    let pfx = ctx.cont_prefix(list);
                    format!(
                        "\n{}",
                        if pfx.contains('>') {
                            pfx
                        } else {
                            pfx.trim_end().to_owned()
                        }
                    )
                } else {
                    String::new()
                };
                let ins = format!("{blank}\n{lead}{marker}");
                let n = ins.chars().count();
                return Plan::caret_edit(vec![TextEdit::insert(p, ins)], p + n);
            }
        }
    }
    let sep = Ctx::paragraph_sep(&prefix);
    let n = sep.chars().count();
    Plan::caret_edit(vec![TextEdit::insert(p, sep)], p + n)
}

fn split_header(line: &str) -> usize {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').count()
}

/// Leading text before an item's marker on its line, and the marker for a new sibling.
fn new_item_marker(
    doc: &Document,
    item: usize,
    list: Option<usize>,
    task: Option<bool>,
) -> (String, String) {
    let ctx = Ctx::new(doc);
    let ib = ctx.block(item);
    let text = ctx.text();
    let lead_start = text.line_start(ib.range.start);
    let lead = ctx.slice(lead_start..ib.range.start).to_owned();
    let marker_text = ctx.slice(ib.marker.clone()).trim_end().to_owned();
    let mut marker = match list.map(|l| &ctx.block(l).kind) {
        Some(BlockKind::List {
            ordered: true,
            delimiter,
            ..
        }) => {
            let digits: String = marker_text
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            let n: u64 = digits.parse().unwrap_or(1);
            let next = match doc.settings().ordered_numbering {
                crate::settings::OrderedNumbering::Increment => n + 1,
                crate::settings::OrderedNumbering::Repeat => n,
            };
            format!("{next}{delimiter} ")
        }
        Some(BlockKind::List { delimiter, .. }) => format!("{delimiter} "),
        _ => format!("{} ", doc.settings().bullet),
    };
    if task.is_some() {
        marker.push_str("[ ] ");
    }
    (lead, marker)
}

fn enter_empty_item(doc: &Document, item: usize, task: Option<bool>, shift: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let ib = ctx.block(item);
    let text = ctx.text();
    if shift {
        let prefix = ctx.cont_prefix(Some(item));
        let at = ib.range.end;
        let ins = format!("\n{prefix}");
        return Plan::caret_edit(
            vec![TextEdit::insert(at, ins.clone())],
            at + ins.chars().count(),
        );
    }
    let _ = task;
    let list = ib.parent;
    let parent_item = list
        .and_then(|l| ctx.block(l).parent)
        .filter(|&pi| matches!(ctx.block(pi).kind, BlockKind::ListItem { .. }));
    let line_start = text.line_start(ib.range.start);
    if let Some(pi) = parent_item {
        // Nested: outdent one level.
        let w = ctx.block(pi).marker.len();
        let lead = ctx.slice(line_start..ib.range.start);
        let spaces = lead.chars().rev().take_while(|c| *c == ' ').count().min(w);
        let del = ib.range.start - spaces..ib.range.start;
        let caret = ib.range.end - spaces;
        return Plan::caret_edit(vec![TextEdit::delete(del)], caret);
    }
    // Top level: leave the list; the line becomes an empty paragraph.
    let content_end = ib.range.end.max(ib.marker.end).max(ib.aux.end);
    let has_prev = list.is_some_and(|l| ctx.block(l).children.first() != Some(&item));
    let prefix = ctx.cont_prefix(list.and_then(|l| ctx.block(l).parent));
    let replacement = if has_prev {
        format!("\n{prefix}")
    } else {
        String::new()
    };
    let start = ib.range.start;
    let caret = start + replacement.chars().count();
    Plan::caret_edit(vec![TextEdit::new(start..content_end, replacement)], caret)
}

/// Enter on a line that belongs to no block (blank line, empty document,
/// empty quote line).
fn enter_blank_line(doc: &Document, p: usize, shift: bool) -> Plan {
    let text = doc.indexed();
    let ls = text.line_start(p);
    let le = text.line_end(p);
    let line = text.slice(ls..le);
    let markers = line.trim_start().starts_with('>')
        && line.chars().all(|c| c == '>' || c == ' ' || c == '\t');
    if markers && !shift {
        // Empty last paragraph of a quote: exit one quote level.
        let strip = |l: &str| -> String {
            match l.rfind('>') {
                Some(i) => l[..i].trim_end().to_owned(),
                None => l.to_owned(),
            }
        };
        let new_line = strip(line);
        let mut edits = vec![TextEdit::new(ls..le, new_line.clone())];
        let mut caret = ls + new_line.chars().count();
        if ls > 0 {
            let pls = text.line_start(ls - 1);
            let prev = text.slice(pls..ls - 1);
            if prev.trim_start().starts_with('>')
                && prev.chars().all(|c| c == '>' || c == ' ' || c == '\t')
            {
                let stripped = strip(prev);
                let removed = prev.chars().count() - stripped.chars().count();
                edits.insert(0, TextEdit::new(pls..ls - 1, stripped));
                caret -= removed;
            }
        }
        return Plan::caret_edit(edits, caret);
    }
    if markers {
        let ins = format!("\n{}", line);
        return Plan::caret_edit(
            vec![TextEdit::insert(p, ins.clone())],
            p + ins.chars().count(),
        );
    }
    let ins = if shift { "\n" } else { "\n\n" };
    Plan::caret_edit(vec![TextEdit::insert(p, ins)], p + ins.len())
}

/// Backspace.
pub(crate) fn backspace(doc: &Document) -> Plan {
    let sel = doc.selection();
    if let Some(range) = block_selection_range(doc) {
        return Plan::caret_edit(vec![TextEdit::delete(range.clone())], range.start);
    }
    if !sel.is_caret() {
        let r = sel.ordered();
        return Plan::caret_edit(vec![TextEdit::delete(r.clone())], r.start);
    }
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let p = sel.focus;
    if p == 0 {
        return Plan::Noop;
    }
    // Empty auto-paired pair: delete both sides.
    if doc.autopairs.contains(&p) {
        if let (Some(o), Some(c)) = (text.char_before(p), text.char_at(p)) {
            if OPENERS
                .iter()
                .chain(MD_OPENERS.iter())
                .any(|&(a, b)| a == o && b == c)
            {
                return Plan::caret_edit(vec![TextEdit::delete(p - 1..p + 1)], p - 1);
            }
        }
    }
    if let Some(leaf) = ctx.leaf_at(p) {
        let b = ctx.block(leaf);
        let content = b.content_range();
        let at_start = p == content.start && (b.kind.has_inline_content() || b.lines.is_empty());
        match &b.kind {
            BlockKind::Heading { setext, .. } if p == content.start => {
                if *setext {
                    let del = content.end..b.closing.end;
                    return Plan::caret_edit(vec![TextEdit::delete(del)], p);
                }
                let m = b.marker.clone();
                return Plan::caret_edit(vec![TextEdit::delete(m.clone())], m.start);
            }
            BlockKind::Paragraph if at_start => {
                if let Some(plan) = backspace_container_start(doc, leaf, p) {
                    return plan;
                }
                return merge_with_previous(doc, leaf, p);
            }
            BlockKind::ListItem { .. }
                if b.children.is_empty()
                    && p >= b.marker.start
                    && p <= b.range.end.max(b.marker.end).max(b.aux.end) =>
            {
                return outdent_or_unlist(doc, leaf);
            }
            BlockKind::TableCell { .. } if p == content.start => return Plan::Noop,
            BlockKind::CodeFence { .. } | BlockKind::MathBlock { .. } | BlockKind::HtmlBlock
                if b.lines.first().is_some_and(|l| l.start == p) =>
            {
                return Plan::Noop;
            }
            _ => {}
        }
    } else if let Some(prev) = ctx.prev_leaf(p) {
        // Blank area between blocks: merge into the previous block's end.
        let pb = ctx.block(prev);
        let ls = text.line_start(p);
        if text.slice(ls..p).trim().is_empty() && ls == p {
            if !is_text_leaf(&pb.kind) && !matches!(pb.kind, BlockKind::ListItem { .. }) {
                return Plan::Select(Selection::whole_block(pb.id, pb.range.clone()));
            }
            return Plan::caret_edit(vec![TextEdit::delete(pb.range.end..p)], pb.range.end);
        }
    }
    // Delete the previous grapheme cluster.
    let ls = text.line_start(p.saturating_sub(1));
    let line_text = text.slice(ls..p);
    let local = prev_grapheme_boundary(line_text, p - ls);
    let start = ls + local;
    Plan::Edit {
        edits: vec![TextEdit::delete(start..p)],
        selection: Selection::caret(start),
        merge: Some(MergeKind::Delete),
        origin: Origin::Typing,
    }
}

/// Backspace at the start of a container's first paragraph (list item, quote).
fn backspace_container_start(doc: &Document, leaf: usize, p: usize) -> Option<Plan> {
    let ctx = Ctx::new(doc);
    let parent = ctx.block(leaf).parent?;
    let pb = ctx.block(parent);
    if pb.children.first() != Some(&leaf) {
        return None;
    }
    match &pb.kind {
        BlockKind::ListItem { .. } => Some(outdent_or_unlist(doc, parent)),
        BlockKind::BlockQuote | BlockKind::Callout(_) => {
            // Exit one quote level: drop this paragraph's quote markers.
            let text = ctx.text();
            let lines = ctx.block(leaf).lines.clone();
            let mut edits = Vec::new();
            let mut removed_before_caret = 0;
            for l in &lines {
                let ls = text.line_start(l.start);
                let lead = ctx.slice(ls..l.start);
                if let Some(i) = lead.rfind('>') {
                    let gt = ls + lead[..i].chars().count();
                    let end = l
                        .start
                        .min(gt + 1 + usize::from(lead[i + 1..].starts_with(' ')));
                    if l.start <= p {
                        removed_before_caret += end - gt;
                    }
                    edits.push(TextEdit::delete(gt..end));
                }
            }
            if let BlockKind::Callout(_) = pb.kind {
                // The alert marker line stays with the remaining quote.
            }
            if edits.is_empty() {
                return None;
            }
            Some(Plan::caret_edit(edits, p - removed_before_caret))
        }
        _ => None,
    }
}

/// Removes one list level from an item: nested → outdent, top-level →
/// plain paragraph (text kept).
fn outdent_or_unlist(doc: &Document, item: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let ib = ctx.block(item);
    let text = ctx.text();
    let list = ib.parent;
    let parent_item = list
        .and_then(|l| ctx.block(l).parent)
        .filter(|&pi| matches!(ctx.block(pi).kind, BlockKind::ListItem { .. }));
    let p = doc.selection().focus;
    if let Some(pi) = parent_item {
        let w = ctx.block(pi).marker.len();
        let mut edits = Vec::new();
        let mut shift_before = 0;
        let mut ls = text.line_start(ib.range.start);
        let end = ib.range.end.max(ib.marker.end);
        while ls <= end {
            let le = text.line_end(ls);
            let lead: String = text
                .slice(ls..le)
                .chars()
                .take_while(|c| *c == ' ')
                .collect();
            // Only strip indentation that sits before content (after container prefixes the
            // item's own lines start with spaces).
            let n = lead.chars().count().min(w);
            if n > 0 {
                edits.push(TextEdit::delete(ls..ls + n));
                if ls < p {
                    shift_before += n;
                }
            }
            if le >= text.len() {
                break;
            }
            ls = le + 1;
        }
        return Plan::caret_edit(edits, p - shift_before);
    }
    // Top level: remove marker and checkbox.
    let mut del_end = ib.marker.end;
    if ib.aux.end > del_end && matches!(ib.kind, BlockKind::ListItem { task: Some(_) }) {
        del_end = ib.aux.end;
        if text.char_at(del_end) == Some(' ') {
            del_end += 1;
        }
    }
    let del = ib.marker.start..del_end;
    let removed = del.len();
    let has_prev = list.is_some_and(|l| ctx.block(l).children.first() != Some(&item));
    let mut edits = vec![TextEdit::delete(del.clone())];
    let mut caret = p.saturating_sub(removed).max(del.start);
    if has_prev {
        let prefix = ctx.cont_prefix(list.and_then(|l| ctx.block(l).parent));
        edits.insert(
            0,
            TextEdit::insert(
                text.line_start(ib.range.start),
                format!("{}\n", prefix.trim_end()),
            ),
        );
        caret += prefix.trim_end().chars().count() + 1;
    }
    Plan::caret_edit(edits, caret)
}

/// Paragraph start Backspace: merge into the previous editable text block, or
/// select a previous special block first.
fn merge_with_previous(doc: &Document, leaf: usize, p: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let Some(prev) = ctx.prev_leaf(ctx.block(leaf).range.start) else {
        return Plan::Noop;
    };
    let pb = ctx.block(prev);
    if is_text_leaf(&pb.kind) {
        let del_start = if matches!(pb.kind, BlockKind::Heading { setext: false, .. }) {
            pb.content_range().end
        } else {
            pb.range.end
        };
        return Plan::caret_edit(vec![TextEdit::delete(del_start..p)], del_start);
    }
    if let BlockKind::ListItem { .. } = pb.kind {
        let end = pb.range.end.max(pb.marker.end).max(pb.aux.end);
        return Plan::caret_edit(vec![TextEdit::delete(end..p)], end);
    }
    Plan::Select(Selection::whole_block(pb.id, pb.range.clone()))
}

/// Delete (forward).
pub(crate) fn delete_forward(doc: &Document) -> Plan {
    let sel = doc.selection();
    if let Some(range) = block_selection_range(doc) {
        return Plan::caret_edit(vec![TextEdit::delete(range.clone())], range.start);
    }
    if !sel.is_caret() {
        let r = sel.ordered();
        return Plan::caret_edit(vec![TextEdit::delete(r.clone())], r.start);
    }
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let p = sel.focus;
    if p >= text.len() {
        return Plan::Noop;
    }
    if let Some(leaf) = ctx.leaf_at(p) {
        let b = ctx.block(leaf);
        let content = b.content_range();
        if (is_text_leaf(&b.kind) && p == content.end)
            || matches!(b.kind, BlockKind::ListItem { .. }) && b.children.is_empty()
        {
            if let Some(next) = ctx.next_leaf(b.range.end) {
                let nb = ctx.block(next);
                if is_text_leaf(&nb.kind) {
                    return Plan::caret_edit(
                        vec![TextEdit::delete(p..nb.content_range().start)],
                        p,
                    );
                }
                return Plan::Select(Selection::whole_block(nb.id, nb.range.clone()));
            }
            return Plan::Noop;
        }
        if matches!(b.kind, BlockKind::TableCell { .. }) && p == content.end {
            return Plan::Noop;
        }
    }
    let le = text.line_end(p + 1).max(p + 1);
    let line_text = text.slice(p..le);
    let local = next_grapheme_boundary(line_text, 0);
    Plan::Edit {
        edits: vec![TextEdit::delete(p..p + local.max(1))],
        selection: Selection::caret(p),
        merge: Some(MergeKind::Delete),
        origin: Origin::Typing,
    }
}

/// Tab / Shift+Tab.
pub(crate) fn tab(doc: &Document, shift: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let p = doc.selection().focus;
    let Some(leaf) = ctx.leaf_at(p) else {
        return if shift {
            Plan::Noop
        } else {
            Plan::caret_edit(vec![TextEdit::insert(p, "  ")], p + 2)
        };
    };
    let b = ctx.block(leaf);
    match &b.kind {
        BlockKind::TableCell { .. } => super::table::tab_in_cell(doc, leaf, shift),
        BlockKind::CodeFence { .. } | BlockKind::IndentedCode => {
            let width = doc.settings().code_indent.max(1);
            let sel = doc.selection();
            let first = text.line_start(sel.start());
            let last = text.line_start(sel.end());
            if !shift && first == last {
                let col = (p - text.line_start(p)) % width;
                let n = width - col;
                return Plan::caret_edit(vec![TextEdit::insert(p, " ".repeat(n))], p + n);
            }
            // Multi-line (or Shift+Tab): indent / unindent whole lines.
            let prefix_len = ctx.leaf_prefix(leaf).chars().count();
            let mut edits = Vec::new();
            let mut ls = first;
            loop {
                let le = text.line_end(ls);
                let at = ls + prefix_len.min(le - ls);
                if shift {
                    let lead = text
                        .slice(at..le)
                        .chars()
                        .take_while(|c| *c == ' ')
                        .count()
                        .min(width);
                    if lead > 0 {
                        edits.push(TextEdit::delete(at..at + lead));
                    }
                } else {
                    edits.push(TextEdit::insert(at, " ".repeat(width)));
                }
                if ls >= last || le >= text.len() {
                    break;
                }
                ls = le + 1;
            }
            let mapped = sel.mapped(&edits);
            Plan::edit(edits, Selection::range(mapped.anchor, mapped.focus))
        }
        BlockKind::MathBlock { .. } | BlockKind::HtmlBlock | BlockKind::FrontMatter => {
            if shift {
                Plan::Noop
            } else {
                Plan::caret_edit(vec![TextEdit::insert(p, "  ")], p + 2)
            }
        }
        _ => {
            let item = ctx.ancestor(leaf, |k| matches!(k, BlockKind::ListItem { .. }));
            if let Some(item) = item {
                return if shift {
                    outdent_item(doc, item)
                } else {
                    indent_item(doc, item)
                };
            }
            if shift {
                let ls = text.line_start(p);
                let prefix_len = ctx.leaf_prefix(leaf).chars().count();
                let at = ls + prefix_len;
                let n = text
                    .slice(at..text.line_end(p))
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count()
                    .min(2);
                if n == 0 {
                    return Plan::Noop;
                }
                Plan::caret_edit(
                    vec![TextEdit::delete(at..at + n)],
                    p.saturating_sub(n).max(at),
                )
            } else {
                Plan::caret_edit(vec![TextEdit::insert(p, "  ")], p + 2)
            }
        }
    }
}

fn item_lines(doc: &Document, item: usize) -> Vec<usize> {
    let ctx = Ctx::new(doc);
    let text = ctx.text();
    let ib = ctx.block(item);
    let mut out = Vec::new();
    let mut ls = text.line_start(ib.range.start);
    let end = ib.range.end.max(ib.marker.end);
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

fn indent_item(doc: &Document, item: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let ib = ctx.block(item);
    let Some(list) = ib.parent else {
        return Plan::Noop;
    };
    let siblings = &ctx.block(list).children;
    let Some(pos) = siblings.iter().position(|&c| c == item) else {
        return Plan::Noop;
    };
    if pos == 0 {
        return Plan::Hint("list.cannot_indent");
    }
    let prev = siblings[pos - 1];
    let w = ctx.block(prev).marker.len();
    let text = ctx.text();
    let lead_len = ib.range.start - text.line_start(ib.range.start);
    let p = doc.selection().focus;
    let mut edits = Vec::new();
    let mut before = 0;
    for ls in item_lines(doc, item) {
        let at = ls + lead_len.min(text.line_end(ls) - ls);
        edits.push(TextEdit::insert(at, " ".repeat(w)));
        if at <= p {
            before += w;
        }
    }
    Plan::caret_edit(edits, p + before)
}

fn outdent_item(doc: &Document, item: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let ib = ctx.block(item);
    let nested = ib
        .parent
        .and_then(|l| ctx.block(l).parent)
        .is_some_and(|pi| matches!(ctx.block(pi).kind, BlockKind::ListItem { .. }));
    if !nested {
        return Plan::Noop;
    }
    outdent_or_unlist(doc, item)
}
