//! Table editing (`docs/design/editing.md#table-editing`).

use super::{Ctx, Plan};
use crate::document::Document;
use crate::model::{Selection, TextEdit};
use sumi_syntax::{Align, BlockKind};
use unicode_width_shim::display_width;

/// Table commands (Paragraph → Table menu and table toolbar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TableCommand {
    /// Insert a table with `cols` columns and `rows` rows including the header.
    Insert {
        /// Columns (1–40).
        cols: usize,
        /// Rows including the header (2–99).
        rows: usize,
    },
    /// Insert a row above the current row.
    InsertRowAbove,
    /// Insert a row below the current row (Primary+Enter).
    InsertRowBelow,
    /// Insert a column left of the current column.
    InsertColumnLeft,
    /// Insert a column right of the current column.
    InsertColumnRight,
    /// Move the current row up (Alt+↑).
    MoveRowUp,
    /// Move the current row down (Alt+↓).
    MoveRowDown,
    /// Move the current column left (Alt+←).
    MoveColumnLeft,
    /// Move the current column right (Alt+→).
    MoveColumnRight,
    /// Delete the current row (Primary+Shift+Backspace).
    DeleteRow,
    /// Delete the current column.
    DeleteColumn,
    /// Set alignment of the current column.
    Align(Align),
    /// Delete the table.
    DeleteTable,
    /// Align pipes by display width ("Prettify source").
    Prettify,
}

/// Where the caret is inside a table.
struct TablePos {
    table: usize,
    row: usize,
    col: usize,
}

fn locate(doc: &Document) -> Option<TablePos> {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let path = ctx.path(p);
    let table = *path
        .iter()
        .find(|&&i| matches!(ctx.block(i).kind, BlockKind::Table { .. }))?;
    let rows = &ctx.block(table).children;
    let text = ctx.text();
    let row = rows
        .iter()
        .position(|&r| {
            let rb = ctx.block(r);
            text.line_start(rb.range.start) <= p && p <= text.line_end(rb.range.start)
        })
        .or_else(|| {
            // On the delimiter row: treat as header.
            Some(0)
        })?;
    let cells = &ctx.block(rows[row]).children;
    let col = cells
        .iter()
        .position(|&c| {
            let cb = ctx.block(c);
            p <= cb.range.end
        })
        .unwrap_or(cells.len().saturating_sub(1));
    Some(TablePos { table, row, col })
}

/// Model of a table as cell source strings.
struct Grid {
    aligns: Vec<Align>,
    rows: Vec<Vec<String>>, // row 0 = header
}

fn grid(doc: &Document, table: usize) -> Grid {
    let ctx = Ctx::new(doc);
    let tb = ctx.block(table);
    let BlockKind::Table { aligns } = &tb.kind else {
        return Grid {
            aligns: Vec::new(),
            rows: Vec::new(),
        };
    };
    let mut rows: Vec<Vec<String>> = tb
        .children
        .iter()
        .map(|&r| {
            ctx.block(r)
                .children
                .iter()
                .map(|&c| ctx.slice(ctx.block(c).content_range()).to_owned())
                .collect()
        })
        .collect();
    // Missing cells are filled; extra cells are kept (never silently dropped).
    let cols = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(aligns.len());
    for r in &mut rows {
        r.resize(cols, String::new());
    }
    let mut aligns = aligns.clone();
    aligns.resize(cols, Align::None);
    Grid { aligns, rows }
}

fn delim_cell(a: Align, width: usize) -> String {
    let w = width.max(3);
    match a {
        Align::None => "-".repeat(w),
        Align::Left => format!(":{}", "-".repeat(w - 1)),
        Align::Right => format!("{}:", "-".repeat(w - 1)),
        Align::Center => format!(":{}:", "-".repeat(w.saturating_sub(2).max(1))),
    }
}

/// Serializes a grid with the new-structure rule: outer pipes, one space
/// padding; `pretty` aligns columns by display width (CJK = 2).
fn render(g: &Grid, prefix: &str, pretty: bool) -> String {
    let cols = g.aligns.len();
    let widths: Vec<usize> = (0..cols)
        .map(|c| {
            if pretty {
                g.rows
                    .iter()
                    .map(|r| display_width(&r[c]))
                    .max()
                    .unwrap_or(0)
                    .max(3)
            } else {
                0
            }
        })
        .collect();
    let pad = |s: &str, c: usize| -> String {
        if !pretty {
            return s.to_owned();
        }
        let w = display_width(s);
        let extra = widths[c].saturating_sub(w);
        match g.aligns[c] {
            Align::Right => format!("{}{s}", " ".repeat(extra)),
            Align::Center => format!(
                "{}{s}{}",
                " ".repeat(extra / 2),
                " ".repeat(extra - extra / 2)
            ),
            _ => format!("{s}{}", " ".repeat(extra)),
        }
    };
    let row_line = |r: &Vec<String>| -> String {
        let mut s = String::from("|");
        for (c, cell) in r.iter().enumerate() {
            s.push(' ');
            s.push_str(&pad(cell, c));
            s.push_str(" |");
        }
        s
    };
    let mut lines = Vec::new();
    if let Some(h) = g.rows.first() {
        lines.push(row_line(h));
    }
    let mut d = String::from("|");
    for c in 0..cols {
        d.push(' ');
        d.push_str(&delim_cell(g.aligns[c], if pretty { widths[c] } else { 3 }));
        d.push_str(" |");
    }
    lines.push(d);
    for r in g.rows.iter().skip(1) {
        lines.push(row_line(r));
    }
    let sep = format!("\n{prefix}");
    lines.join(&sep)
}

/// Replaces the whole table text, placing the caret in cell (row, col).
fn rewrite(doc: &Document, table: usize, g: &Grid, row: usize, col: usize, pretty: bool) -> Plan {
    let ctx = Ctx::new(doc);
    let tb = ctx.block(table);
    let prefix = ctx.leaf_prefix(table);
    let body = render(g, &prefix, pretty);
    // Caret: find the cell content position within the rendered text.
    let lines: Vec<&str> = body.split('\n').collect();
    let line_idx = if row == 0 { 0 } else { row + 1 };
    let mut offset = 0usize;
    for l in lines.iter().take(line_idx) {
        offset += l.chars().count() + 1;
    }
    let line = lines.get(line_idx).copied().unwrap_or("");
    let mut pipes = 0;
    let mut caret_in_line = line.chars().count();
    let skip = if line_idx == 0 {
        0
    } else {
        prefix.chars().count()
    };
    for (i, ch) in line.chars().enumerate().skip(skip) {
        if ch == '|' {
            if pipes == col {
                let cell = g
                    .rows
                    .get(row)
                    .and_then(|r| r.get(col))
                    .map_or(0, |s| s.chars().count());
                caret_in_line = i + 2 + cell;
                if !pretty {
                    caret_in_line = i + 2 + cell;
                }
                break;
            }
            pipes += 1;
        }
    }
    let caret = tb.range.start + offset + caret_in_line.min(line.chars().count());
    Plan::caret_edit(vec![TextEdit::new(tb.range.clone(), body)], caret)
}

pub(crate) fn run(doc: &Document, cmd: &TableCommand) -> Plan {
    if let TableCommand::Insert { cols, rows } = *cmd {
        return insert_table(doc, cols.clamp(1, 40), rows.clamp(2, 99));
    }
    let Some(pos) = locate(doc) else {
        return Plan::Noop;
    };
    let mut g = grid(doc, pos.table);
    let cols = g.aligns.len();
    let (row, col) = (pos.row, pos.col.min(cols.saturating_sub(1)));
    match cmd {
        TableCommand::InsertRowBelow => insert_row_below(doc, &pos),
        TableCommand::InsertRowAbove => {
            if row == 0 {
                // The header always stays first: insert as the first data row.
                g.rows.insert(1, vec![String::new(); cols]);
                rewrite_rows_only(doc, pos.table, &g, 1, col)
            } else {
                g.rows.insert(row, vec![String::new(); cols]);
                rewrite_rows_only(doc, pos.table, &g, row, col)
            }
        }
        TableCommand::InsertColumnLeft | TableCommand::InsertColumnRight => {
            let at = if matches!(cmd, TableCommand::InsertColumnLeft) {
                col
            } else {
                col + 1
            };
            for r in &mut g.rows {
                r.insert(at, String::new());
            }
            g.aligns.insert(at, Align::None);
            rewrite(doc, pos.table, &g, row, at, false)
        }
        TableCommand::MoveRowUp => {
            if row <= 1 {
                return Plan::Noop;
            }
            g.rows.swap(row, row - 1);
            rewrite_rows_only(doc, pos.table, &g, row - 1, col)
        }
        TableCommand::MoveRowDown => {
            if row == 0 || row + 1 >= g.rows.len() {
                return Plan::Noop;
            }
            g.rows.swap(row, row + 1);
            rewrite_rows_only(doc, pos.table, &g, row + 1, col)
        }
        TableCommand::MoveColumnLeft | TableCommand::MoveColumnRight => {
            let left = matches!(cmd, TableCommand::MoveColumnLeft);
            if (left && col == 0) || (!left && col + 1 >= cols) {
                return Plan::Noop;
            }
            let other = if left { col - 1 } else { col + 1 };
            for r in &mut g.rows {
                r.swap(col, other);
            }
            g.aligns.swap(col, other);
            rewrite(doc, pos.table, &g, row, other, false)
        }
        TableCommand::DeleteRow => {
            if row == 0 {
                return Plan::Hint("table.cannot_delete_header");
            }
            g.rows.remove(row);
            let new_row = row.min(g.rows.len() - 1);
            rewrite_rows_only(doc, pos.table, &g, new_row, col)
        }
        TableCommand::DeleteColumn => {
            if cols <= 1 {
                return delete_table(doc, pos.table);
            }
            for r in &mut g.rows {
                r.remove(col);
            }
            g.aligns.remove(col);
            rewrite(doc, pos.table, &g, row, col.min(cols - 2), false)
        }
        TableCommand::Align(a) => {
            g.aligns[col] = *a;
            rewrite_delimiter(doc, pos.table, &g)
        }
        TableCommand::DeleteTable => delete_table(doc, pos.table),
        TableCommand::Prettify => rewrite(doc, pos.table, &g, row, col, true),
        TableCommand::Insert { .. } => Plan::Noop,
    }
}

/// Rewrites only the data-row lines (header and delimiter stay byte-identical).
fn rewrite_rows_only(doc: &Document, table: usize, g: &Grid, row: usize, col: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let tb = ctx.block(table);
    let text = ctx.text();
    let prefix = ctx.leaf_prefix(table);
    let data_start = text.line_end(tb.aux.start);
    let original_rows: Vec<String> = tb
        .children
        .iter()
        .skip(1)
        .map(|&r| {
            ctx.slice(
                text.line_start(ctx.block(r).range.start)..text.line_end(ctx.block(r).range.start),
            )
            .to_owned()
        })
        .collect();
    let mut out = String::new();
    let mut caret = None;
    for (i, r) in g.rows.iter().enumerate().skip(1) {
        out.push('\n');
        let line_start = data_start + out.chars().count();
        // Reuse untouched original lines verbatim when their cells are unchanged.
        let reused = original_rows.iter().find(|l| {
            let cells: Vec<String> = sumi_syntax_cells(l, &prefix);
            &cells == r
        });
        let line = match reused {
            Some(l) => l.clone(),
            None => {
                let mut s = prefix.clone();
                s.push('|');
                for c in r {
                    s.push(' ');
                    s.push_str(c);
                    s.push_str(" |");
                }
                s
            }
        };
        if i == row {
            let mut pipes = 0;
            for (k, ch) in line.chars().enumerate().skip(prefix.chars().count()) {
                if ch == '|' {
                    if pipes == col {
                        let len = r.get(col).map_or(0, |c| c.chars().count());
                        caret = Some(line_start + k + 2 + len);
                        break;
                    }
                    pipes += 1;
                }
            }
        }
        out.push_str(&line);
    }
    let end = tb.range.end;
    let caret = caret
        .unwrap_or(data_start)
        .min(data_start + out.chars().count());
    Plan::caret_edit(vec![TextEdit::new(data_start..end, out)], caret)
}

fn sumi_syntax_cells(line: &str, prefix: &str) -> Vec<String> {
    let body: String = line.chars().skip(prefix.chars().count()).collect();
    let inner = body.trim();
    let inner = inner.strip_prefix('|').unwrap_or(inner);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            cur.push(c);
            if let Some(n) = chars.next() {
                cur.push(n);
            }
        } else if c == '|' {
            cells.push(cur.trim().to_owned());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    cells.push(cur.trim().to_owned());
    cells
}

fn rewrite_delimiter(doc: &Document, table: usize, g: &Grid) -> Plan {
    let ctx = Ctx::new(doc);
    let tb = ctx.block(table);
    let mut d = String::from("|");
    for a in &g.aligns {
        d.push(' ');
        d.push_str(&delim_cell(*a, 3));
        d.push_str(" |");
    }
    Plan::edit(vec![TextEdit::new(tb.aux.clone(), d)], doc.selection())
}

fn delete_table(doc: &Document, table: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let tb = ctx.block(table);
    let mut s = doc.clone();
    s.set_selection(Selection::whole_block(tb.id, tb.range.clone()));
    match super::block_selection_range(&s) {
        Some(r) => Plan::caret_edit(vec![TextEdit::delete(r.clone())], r.start),
        None => Plan::Noop,
    }
}

fn insert_table(doc: &Document, cols: usize, rows: usize) -> Plan {
    let ctx = Ctx::new(doc);
    let p = doc.selection().focus;
    let g = Grid {
        aligns: vec![Align::None; cols],
        rows: vec![vec![String::new(); cols]; rows],
    };
    let (at, prefix, sep_before) = match ctx.leaf_at(p) {
        Some(leaf) => {
            let b = ctx.block(leaf);
            let empty = matches!(b.kind, BlockKind::Paragraph) && b.content_range().is_empty();
            (b.range.end, ctx.leaf_prefix(leaf), !empty)
        }
        None => (p, String::new(), false),
    };
    let body = render(&g, &prefix, false);
    let before = if sep_before {
        Ctx::paragraph_sep(&prefix)
    } else {
        String::new()
    };
    let caret = at + before.chars().count() + 2;
    Plan::caret_edit(vec![TextEdit::insert(at, format!("{before}{body}"))], caret)
}

fn insert_row_below(doc: &Document, pos: &TablePos) -> Plan {
    let ctx = Ctx::new(doc);
    let tb = ctx.block(pos.table);
    let text = ctx.text();
    let row_block = ctx.block(tb.children[pos.row]);
    // Below the header means below the delimiter row.
    let line_end = if pos.row == 0 {
        text.line_end(tb.aux.start)
    } else {
        text.line_end(row_block.range.start)
    };
    let cols = grid(doc, pos.table).aligns.len().max(1);
    let prefix = ctx.leaf_prefix(pos.table);
    let row = format!("|{}", "  |".repeat(cols));
    let ins = format!("\n{prefix}{row}");
    let caret = line_end + 1 + prefix.chars().count() + 2;
    Plan::caret_edit(vec![TextEdit::insert(line_end, ins)], caret)
}

/// Primary+Enter: insert a data row below in tables; elsewhere insert a paragraph below.
pub(crate) fn primary_enter(doc: &Document) -> Plan {
    match locate(doc) {
        Some(pos) => insert_row_below(doc, &pos),
        None => super::blocks::run(doc, &super::BlockCommand::InsertParagraphBelow),
    }
}

/// Enter / Shift+Enter inside a cell (V21, V23).
pub(crate) fn enter_in_cell(doc: &Document, _cell: usize, shift: bool) -> Plan {
    let p = doc.selection().focus;
    if shift {
        return Plan::caret_edit(vec![TextEdit::insert(p, "<br>")], p + 4);
    }
    let Some(pos) = locate(doc) else {
        return Plan::Noop;
    };
    let ctx = Ctx::new(doc);
    let tb = ctx.block(pos.table);
    if pos.row + 1 < tb.children.len() {
        let next_row = ctx.block(tb.children[pos.row + 1]);
        let target = next_row
            .children
            .get(pos.col)
            .or(next_row.children.last())
            .map(|&c| ctx.block(c).content_range().end);
        return match target {
            Some(t) => Plan::Select(Selection::caret(t)),
            None => Plan::Noop,
        };
    }
    // Last row: move to the adjacent block below; never add a data row.
    let end = tb.range.end;
    match ctx.next_leaf(end) {
        Some(next) => Plan::Select(Selection::caret(ctx.block(next).content_range().start)),
        None => {
            let prefix = ctx.leaf_prefix(pos.table);
            let sep = Ctx::paragraph_sep(&prefix);
            let n = sep.chars().count();
            Plan::caret_edit(vec![TextEdit::insert(end, sep)], end + n)
        }
    }
}

/// Tab / Shift+Tab inside a cell: move between cells (V24).
pub(crate) fn tab_in_cell(doc: &Document, _cell: usize, shift: bool) -> Plan {
    let Some(pos) = locate(doc) else {
        return Plan::Noop;
    };
    let ctx = Ctx::new(doc);
    let tb = ctx.block(pos.table);
    let cells: Vec<usize> = tb
        .children
        .iter()
        .flat_map(|&r| ctx.block(r).children.clone())
        .collect();
    let current = ctx
        .block(tb.children[pos.row])
        .children
        .get(pos.col)
        .copied();
    let Some(i) = current.and_then(|c| cells.iter().position(|&x| x == c)) else {
        return Plan::Noop;
    };
    let target = if shift {
        i.checked_sub(1)
    } else {
        (i + 1 < cells.len()).then_some(i + 1)
    };
    match target {
        Some(t) => Plan::Select(Selection::caret(ctx.block(cells[t]).content_range().end)),
        None => Plan::Noop,
    }
}

/// Display width with East Asian wide/fullwidth characters counted as 2.
mod unicode_width_shim {
    pub(super) fn display_width(s: &str) -> usize {
        s.chars().map(|c| if is_wide(c) { 2 } else { 1 }).sum()
    }

    fn is_wide(c: char) -> bool {
        matches!(c as u32,
            0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD)
    }
}
