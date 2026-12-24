//! Code block tools (`docs/design/editing.md#code-editing-surface`).

use super::{Ctx, Plan};
use crate::document::Document;
use crate::model::{Selection, TextEdit};
use std::ops::Range;
use sumi_syntax::BlockKind;

/// The content of a code block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSource {
    /// Fence info string (empty for indented code).
    pub info: String,
    /// Content lines without container prefixes, joined with LF.
    pub text: String,
    /// Content lines touched by the selection.
    pub selected: Range<usize>,
}

fn block_at(doc: &Document) -> Option<usize> {
    let ctx = Ctx::new(doc);
    let range = doc.selection().ordered();
    let leaf = ctx.leaf_at(range.start)?;
    let block = ctx.block(leaf);
    (matches!(
        block.kind,
        BlockKind::CodeFence { .. } | BlockKind::IndentedCode
    ) && range.end <= block.range.end)
        .then_some(leaf)
}

/// The code block containing the whole selection.
#[must_use]
pub fn code_source_at(doc: &Document) -> Option<CodeSource> {
    let ctx = Ctx::new(doc);
    let block = ctx.block(block_at(doc)?);
    let info = match block.kind {
        BlockKind::CodeFence { .. } => ctx.slice(block.aux.clone()).trim().to_owned(),
        _ => String::new(),
    };
    let lines: Vec<&str> = block.lines.iter().map(|l| ctx.slice(l.clone())).collect();
    let sel = doc.selection().ordered();
    let first = block.lines.iter().take_while(|l| l.end < sel.start).count();
    let mut last = block
        .lines
        .iter()
        .take_while(|l| l.start <= sel.end)
        .count();
    // A selection ending at the start of a line does not include that line.
    if last > first + 1 && block.lines[last - 1].start == sel.end {
        last -= 1;
    }
    Some(CodeSource {
        info,
        text: lines.join("\n"),
        selected: first.min(last)..last,
    })
}

/// Rewrites the indentation of the given content lines as one edit group.
pub(crate) fn indent(doc: &Document, lines: &[(usize, String)]) -> Plan {
    let Some(leaf) = block_at(doc) else {
        return Plan::Noop;
    };
    let ctx = Ctx::new(doc);
    let block = ctx.block(leaf);
    let mut edits = Vec::new();
    for (i, indent) in lines {
        let Some(line) = block.lines.get(*i) else {
            return Plan::Noop;
        };
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            return Plan::Noop;
        }
        let old: String = ctx
            .slice(line.clone())
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .collect();
        if old != *indent {
            let end = line.start + old.chars().count();
            edits.push(TextEdit::new(line.start..end, indent.clone()));
        }
    }
    if edits.is_empty() {
        return Plan::Noop;
    }
    edits.sort_by_key(|e| e.range.start);
    let sel = doc.selection();
    let map = |pos: usize| {
        let mut delta = 0isize;
        for e in &edits {
            let new = e.text.chars().count();
            if e.range.end <= pos {
                delta += new as isize - e.range.len() as isize;
            } else if e.range.start <= pos {
                // Inside the old indentation: keep the column when possible.
                return (e.range.start as isize + delta) as usize + (pos - e.range.start).min(new);
            }
        }
        (pos as isize + delta).max(0) as usize
    };
    let selection = Selection {
        anchor: map(sel.anchor),
        focus: map(sel.focus),
        ..sel
    };
    Plan::edit(edits, selection)
}
