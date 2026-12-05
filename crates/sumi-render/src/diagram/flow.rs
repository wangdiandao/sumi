//! `flow` fences: a native port of the flowchart.js syntax
//! ([A4](../../../../docs/architecture.md#a4)).
//!
//! Syntax (as accepted by flowchart.js):
//!
//! ```text
//! st=>start: Start
//! op=>operation: Work|past:>https://example.com[blank]
//! cond=>condition: Yes or No?
//! io=>inputoutput: Read input
//! sub=>subroutine: Subroutine
//! para=>parallel: Parallel tasks
//! e=>end: End
//!
//! st->op->cond
//! cond(yes)->io->e
//! cond(no, right)->sub(left)->op
//! para(path1, bottom)->e
//! st@>op({"stroke":"Red"})
//! ```
//!
//! - `key=>type: text` defines a symbol. Types: `start`, `end`,
//!   `operation`, `inputoutput`, `input`, `output`, `subroutine`,
//!   `condition`, `parallel`. Text may contain `\n`; a following line without
//!   `=>`, `->` or `@>` continues the previous line. `|flowstate`, `:>link`
//!   and `:$callback` suffixes are parsed and then ignored: links and
//!   callbacks are never active in a diagram (`docs/design/rendering.md#security-export`).
//! - `a->b->c` connects symbols. `cond(yes|no[, dir])`,
//!   `para(path1|path2|path3[, dir])` and `sym(dir)` choose the branch and
//!   the side the connection leaves from (`top`, `bottom`, `left`, `right`).
//!   `true` / `false` are aliases of `yes` / `no`. A later connection from
//!   the same branch replaces an earlier one, as in flowchart.js.
//! - `a@>b({"stroke":"Red","stroke-width":2})` styles a connection.
//!
//! Layout is a deterministic grid: starting from the first `start` symbol
//! (then any symbol not yet placed, in definition order), each target is
//! placed one cell away from its source in the connection's direction
//! (default: `bottom`; condition `no` → `right`; parallel `path2` → `right`,
//! `path3` → `top`), skipping occupied cells. Connections are orthogonal
//! polylines with an arrowhead.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::geometry::{
    Palette, escape_text, label_lines, num, open_svg, text_block, write_text, write_text_anchored,
};
use super::{Checkpoint, DiagramBudget, DiagramError, DiagramOptions, SourceLocation};

/// Symbol kinds of flowchart.js.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    /// `start`: rounded terminal.
    Start,
    /// `end`: rounded terminal.
    End,
    /// `operation`: rectangle.
    Operation,
    /// `inputoutput` / `input` / `output`: parallelogram.
    InputOutput,
    /// `subroutine`: rectangle with double sides.
    Subroutine,
    /// `condition`: diamond with `yes` / `no` branches.
    Condition,
    /// `parallel`: rectangle with `path1`..`path3` branches.
    Parallel,
}

impl SymbolKind {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "start" => Self::Start,
            "end" => Self::End,
            "operation" => Self::Operation,
            "inputoutput" | "input" | "output" => Self::InputOutput,
            "subroutine" => Self::Subroutine,
            "condition" => Self::Condition,
            "parallel" => Self::Parallel,
            _ => return None,
        })
    }
}

/// The side a connection leaves its source from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Upwards.
    Top,
    /// Downwards.
    Bottom,
    /// To the left.
    Left,
    /// To the right.
    Right,
}

impl Direction {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => return None,
        })
    }

    fn delta(self) -> (i32, i32) {
        match self {
            Self::Top => (0, -1),
            Self::Bottom => (0, 1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    fn unit(self) -> (f64, f64) {
        let (x, y) = self.delta();
        (f64::from(x), f64::from(y))
    }
}

/// The outgoing branch of a symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Branch {
    /// The single `next` connection of ordinary symbols.
    Next,
    /// Condition `yes`.
    Yes,
    /// Condition `no`.
    No,
    /// Parallel `path1`.
    Path1,
    /// Parallel `path2`.
    Path2,
    /// Parallel `path3`.
    Path3,
}

impl Branch {
    fn default_direction(self) -> Direction {
        match self {
            Self::No | Self::Path2 => Direction::Right,
            Self::Path3 => Direction::Top,
            Self::Next | Self::Yes | Self::Path1 => Direction::Bottom,
        }
    }
}

/// A defined symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// The key used in connections.
    pub key: String,
    /// Its kind.
    pub kind: SymbolKind,
    /// Display text (may contain newlines).
    pub text: String,
}

/// A connection from one symbol's branch to another symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    /// Source symbol index.
    pub from: usize,
    /// Source branch.
    pub branch: Branch,
    /// Target symbol index.
    pub to: usize,
    /// Explicit direction, if given.
    pub direction: Option<Direction>,
    /// Stroke color from `@>` styling.
    pub stroke: Option<String>,
    /// Stroke width from `@>` styling.
    pub stroke_width: Option<f64>,
}

impl Connection {
    /// The effective direction.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.direction
            .unwrap_or_else(|| self.branch.default_direction())
    }
}

/// A parsed flow chart.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowChart {
    /// Symbols in definition order.
    pub symbols: Vec<Symbol>,
    /// Connections ordered by source symbol and branch; at most one per
    /// `(from, branch)`.
    pub connections: Vec<Connection>,
}

struct Line<'a> {
    text: String,
    /// Byte offset of the logical line in the source.
    start: usize,
    source: &'a str,
}

impl Line<'_> {
    fn error(&self, message: impl Into<String>) -> DiagramError {
        let first = self.text.lines().next().unwrap_or_default();
        DiagramError::Syntax {
            message: message.into(),
            location: Some(SourceLocation::from_byte_range(
                self.source,
                self.start,
                self.start + first.len(),
            )),
        }
    }
}

/// Joins logical lines the way flowchart.js does: a backslash before a
/// newline continues the line, and a line without `=>`, `->` or `@>` is
/// appended to the previous one.
fn logical_lines(source: &str) -> Vec<Line<'_>> {
    let mut raw: Vec<(usize, String)> = Vec::new();
    let mut start = 0;
    let mut current = String::new();
    let bytes = source.as_bytes();
    for (i, c) in source.char_indices() {
        if c == '\n' {
            if i > 0 && bytes[i - 1] == b'\\' {
                current.pop();
                current.push('\n');
                continue;
            }
            raw.push((start, std::mem::take(&mut current)));
            start = i + 1;
        } else {
            current.push(c);
        }
    }
    raw.push((start, current));
    let mut lines: Vec<Line<'_>> = Vec::new();
    for (start, text) in raw {
        let text = text.trim_end_matches('\r').to_owned();
        if text.trim().is_empty() {
            continue;
        }
        let is_statement = text.contains("=>") || text.contains("->") || text.contains("@>");
        match lines.last_mut() {
            Some(prev) if !is_statement => {
                prev.text.push('\n');
                prev.text.push_str(text.trim());
            }
            _ => lines.push(Line {
                text,
                start,
                source,
            }),
        }
    }
    lines
}

/// Parses `flow` source.
///
/// # Errors
///
/// [`DiagramError::Syntax`] with the line of the first problem (unknown
/// symbol type, undefined symbol, malformed branch), or
/// [`DiagramError::TooLarge`] when the element budget is exceeded.
pub fn parse(source: &str, budget: &DiagramBudget) -> Result<FlowChart, DiagramError> {
    parse_checked(source, budget, None)
}

fn parse_checked(
    source: &str,
    budget: &DiagramBudget,
    checkpoint: Option<&Checkpoint<'_>>,
) -> Result<FlowChart, DiagramError> {
    let mut chart = FlowChart::default();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    let mut connections: BTreeMap<(usize, Branch), Connection> = BTreeMap::new();
    let lines = logical_lines(source);
    // Definitions first: flowchart.js resolves keys after reading every
    // definition, so connections may precede them.
    for line in &lines {
        if let Some(cp) = checkpoint {
            cp.check()?;
        }
        let text = line.text.trim();
        if !text.contains("=>") || text.find("->").is_some_and(|a| Some(a) < text.find("=>")) {
            continue;
        }
        let (key, rest) = text.split_once("=>").unwrap_or_default();
        let key = strip_params(key).trim();
        if key.is_empty() {
            return Err(line.error("missing symbol name before `=>`"));
        }
        let (kind, mut body) = match rest.split_once(": ") {
            Some((kind, body)) => (kind, body.to_owned()),
            None => (rest.split(":>").next().unwrap_or(rest), String::new()),
        };
        let kind_name = kind.split('\n').next().unwrap_or(kind).trim();
        let kind = SymbolKind::parse(kind_name)
            .ok_or_else(|| line.error(format!("unknown symbol type `{kind_name}`")))?;
        // `:$callback` and `:>link[target]` are inactive in Sumi.
        if let Some(i) = body.find(":$") {
            body.truncate(i);
        } else if let Some(i) = body.find(":>") {
            body.truncate(i);
        }
        // `text|flowstate`.
        if let Some(i) = body.rfind('|') {
            body.truncate(i);
        }
        let symbol = Symbol {
            key: key.to_owned(),
            kind,
            text: body,
        };
        match index.get(key) {
            Some(&i) => chart.symbols[i] = symbol,
            None => {
                index.insert(key.to_owned(), chart.symbols.len());
                chart.symbols.push(symbol);
            }
        }
        if chart.symbols.len() > budget.max_elements {
            return Err(too_large(chart.symbols.len(), budget));
        }
    }
    for line in &lines {
        if let Some(cp) = checkpoint {
            cp.check()?;
        }
        let text = line.text.trim();
        let def_at = text.find("=>");
        let flow_at = text.find("->");
        let style_at = text.find("@>");
        if def_at.is_some() && flow_at.is_none_or(|f| Some(f) > def_at) {
            continue;
        }
        if let Some(at) = style_at.filter(|s| flow_at.is_none_or(|f| *s < f)) {
            apply_style(line, &text[..at], &text[at + 2..], &index, &mut connections)?;
            continue;
        }
        let parts: Vec<&str> = text.split("->").collect();
        for pair in parts.windows(2) {
            let (from_key, branch, direction) = parse_ref(line, pair[0])?;
            let (to_key, _, _) = parse_ref(line, pair[1])?;
            let from = lookup(line, &index, &from_key)?;
            let to = lookup(line, &index, &to_key)?;
            let kind = chart.symbols[from].kind;
            let branch = match (kind, branch.as_deref()) {
                (SymbolKind::Condition, Some("yes" | "true")) => Branch::Yes,
                (SymbolKind::Condition, Some("no" | "false")) => Branch::No,
                (SymbolKind::Condition, _) => {
                    return Err(line.error(format!(
                        "condition `{from_key}` needs a `yes` or `no` branch"
                    )));
                }
                (SymbolKind::Parallel, Some("path1")) => Branch::Path1,
                (SymbolKind::Parallel, Some("path2")) => Branch::Path2,
                (SymbolKind::Parallel, Some("path3")) => Branch::Path3,
                (SymbolKind::Parallel, _) => {
                    return Err(line.error(format!(
                        "parallel `{from_key}` needs a `path1`, `path2` or `path3` branch"
                    )));
                }
                (_, None) => Branch::Next,
                (_, Some(other)) => {
                    return Err(line.error(format!("unknown branch `{other}` of `{from_key}`")));
                }
            };
            let entry = connections.entry((from, branch)).or_insert(Connection {
                from,
                branch,
                to,
                direction: None,
                stroke: None,
                stroke_width: None,
            });
            entry.to = to;
            entry.direction = direction;
            if connections.len() + chart.symbols.len() > budget.max_elements {
                return Err(too_large(connections.len() + chart.symbols.len(), budget));
            }
        }
    }
    chart.connections = connections.into_values().collect();
    Ok(chart)
}

fn too_large(actual: usize, budget: &DiagramBudget) -> DiagramError {
    DiagramError::TooLarge {
        limit: "max_elements",
        actual: actual as u64,
        maximum: budget.max_elements as u64,
    }
}

fn strip_params(key: &str) -> &str {
    key.find('(').map_or(key, |i| &key[..i])
}

fn lookup(
    line: &Line<'_>,
    index: &BTreeMap<String, usize>,
    key: &str,
) -> Result<usize, DiagramError> {
    index
        .get(key)
        .copied()
        .ok_or_else(|| line.error(format!("undefined symbol `{key}`")))
}

/// Parses `key`, `key(dir)`, `key(branch)` or `key(branch, dir)`.
fn parse_ref(
    line: &Line<'_>,
    s: &str,
) -> Result<(String, Option<String>, Option<Direction>), DiagramError> {
    let s = s.trim();
    let Some(open) = s.find('(') else {
        if s.is_empty() {
            return Err(line.error("missing symbol name around `->`"));
        }
        return Ok((s.to_owned(), None, None));
    };
    let key = s[..open].trim().to_owned();
    let inner = s[open + 1..]
        .strip_suffix(')')
        .ok_or_else(|| line.error(format!("unclosed `(` after `{key}`")))?;
    let args: Vec<String> = inner
        .split(',')
        .map(|a| a.trim().to_ascii_lowercase())
        .collect();
    let mut branch = None;
    let mut direction = None;
    for arg in args.iter().filter(|a| !a.is_empty()) {
        if let Some(d) = Direction::parse(arg) {
            direction = Some(d);
        } else if branch.is_none() {
            branch = Some(arg.clone());
        } else {
            return Err(line.error(format!("unexpected `{arg}` after `{key}`")));
        }
    }
    Ok((key, branch, direction))
}

fn apply_style(
    line: &Line<'_>,
    from: &str,
    rest: &str,
    index: &BTreeMap<String, usize>,
    connections: &mut BTreeMap<(usize, Branch), Connection>,
) -> Result<(), DiagramError> {
    let (from_key, branch, _) = parse_ref(line, from)?;
    let from = lookup(line, index, &from_key)?;
    let rest = rest.trim();
    let open = rest
        .find('(')
        .ok_or_else(|| line.error("expected `(` with a style object after `@>`"))?;
    let to = lookup(line, index, rest[..open].trim())?;
    let json = rest[open + 1..]
        .strip_suffix(')')
        .ok_or_else(|| line.error("unclosed style object"))?;
    let style: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(json).map_err(|e| line.error(format!("invalid style object: {e}")))?;
    for conn in connections.values_mut() {
        let branch_ok = match branch.as_deref() {
            None => true,
            Some("yes" | "true") => conn.branch == Branch::Yes,
            Some("no" | "false") => conn.branch == Branch::No,
            Some("path1") => conn.branch == Branch::Path1,
            Some("path2") => conn.branch == Branch::Path2,
            Some("path3") => conn.branch == Branch::Path3,
            Some(_) => false,
        };
        if conn.from == from && conn.to == to && branch_ok {
            if let Some(c) = style.get("stroke").and_then(|v| v.as_str())
                && is_safe_color(c)
            {
                conn.stroke = Some(c.to_owned());
            }
            if let Some(w) = style.get("stroke-width").and_then(stroke_width) {
                conn.stroke_width = Some(w);
            }
        }
    }
    Ok(())
}

fn stroke_width(v: &serde_json::Value) -> Option<f64> {
    let w = match v {
        serde_json::Value::Number(n) => n.as_f64()?,
        serde_json::Value::String(s) => s.trim().trim_end_matches("px").parse().ok()?,
        _ => return None,
    };
    (w.is_finite() && (0.0..=20.0).contains(&w)).then_some(w)
}

/// Accepts `#rgb`-style hex colors and plain color keywords only.
fn is_safe_color(c: &str) -> bool {
    let c = c.trim();
    match c.strip_prefix('#') {
        Some(hex) => {
            matches!(hex.len(), 3 | 4 | 6 | 8) && hex.chars().all(|h| h.is_ascii_hexdigit())
        }
        None => !c.is_empty() && c.len() <= 32 && c.chars().all(|h| h.is_ascii_alphabetic()),
    }
}

/// A placed symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedSymbol {
    /// Symbol index.
    pub symbol: usize,
    /// Grid column (0-based, left to right).
    pub column: usize,
    /// Grid row (0-based, top to bottom).
    pub row: usize,
    /// Centre x in pixels.
    pub cx: f64,
    /// Centre y in pixels.
    pub cy: f64,
    /// Shape width.
    pub width: f64,
    /// Shape height.
    pub height: f64,
}

/// A routed connection.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutedConnection {
    /// Index into [`FlowChart::connections`].
    pub connection: usize,
    /// Polyline points; the last point touches the target.
    pub points: Vec<(f64, f64)>,
}

/// The deterministic layout of a [`FlowChart`].
#[derive(Debug, Clone, PartialEq)]
pub struct FlowLayout {
    /// One entry per symbol, in symbol order.
    pub symbols: Vec<PlacedSymbol>,
    /// One entry per connection, in connection order.
    pub connections: Vec<RoutedConnection>,
    /// Total width.
    pub width: f64,
    /// Total height.
    pub height: f64,
}

const H_GAP: f64 = 50.0;
const V_GAP: f64 = 40.0;
const STUB: f64 = 18.0;
const MARGIN: f64 = 12.0;
const PAD_X: f64 = 14.0;
const PAD_Y: f64 = 9.0;

fn symbol_size(symbol: &Symbol, font_size: f64) -> (f64, f64) {
    let (tw, th) = text_block(&label_lines(&symbol.text), font_size);
    let (w, h) = (tw + 2.0 * PAD_X, th + 2.0 * PAD_Y);
    match symbol.kind {
        // A diamond needs twice the text box to contain it.
        SymbolKind::Condition => ((tw + 2.0 * PAD_X) * 1.6, (th + 2.0 * PAD_Y) * 1.7),
        SymbolKind::InputOutput => (w + 20.0, h),
        SymbolKind::Subroutine => (w + 16.0, h),
        _ => (w.max(40.0), h),
    }
}

/// Lays out a parsed chart.
#[must_use]
pub fn layout(chart: &FlowChart, font_size: f64) -> FlowLayout {
    layout_checked(chart, font_size, None).unwrap_or_else(|_| FlowLayout {
        symbols: Vec::new(),
        connections: Vec::new(),
        width: 0.0,
        height: 0.0,
    })
}

fn layout_checked(
    chart: &FlowChart,
    font_size: f64,
    checkpoint: Option<&Checkpoint<'_>>,
) -> Result<FlowLayout, DiagramError> {
    let n = chart.symbols.len();
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, c) in chart.connections.iter().enumerate() {
        outgoing[c.from].push(i);
    }
    let mut cell: Vec<Option<(i32, i32)>> = vec![None; n];
    let mut occupied: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    let roots = chart
        .symbols
        .iter()
        .position(|s| s.kind == SymbolKind::Start)
        .into_iter()
        .chain(0..n);
    for root in roots {
        if cell[root].is_some() {
            continue;
        }
        // New trees go to the right of everything placed so far.
        let x = occupied.keys().map(|k| k.0 + 1).max().unwrap_or(0);
        let mut at = (x, 0);
        while occupied.contains_key(&at) {
            at.1 += 1;
        }
        cell[root] = Some(at);
        occupied.insert(at, root);
        let mut stack = vec![root];
        while let Some(s) = stack.pop() {
            if let Some(cp) = checkpoint {
                cp.check()?;
            }
            let Some(from) = cell[s] else { continue };
            // Reverse so the first branch is explored first.
            let mut next = Vec::new();
            for &ci in &outgoing[s] {
                let c = &chart.connections[ci];
                if cell[c.to].is_some() {
                    continue;
                }
                let (dx, dy) = c.direction().delta();
                let mut at = (from.0 + dx, from.1 + dy);
                while occupied.contains_key(&at) {
                    at = (at.0 + dx, at.1 + dy);
                }
                cell[c.to] = Some(at);
                occupied.insert(at, c.to);
                next.push(c.to);
            }
            stack.extend(next.into_iter().rev());
        }
    }
    let cells: Vec<(i32, i32)> = cell.into_iter().map(Option::unwrap_or_default).collect();
    let min_x = cells.iter().map(|c| c.0).min().unwrap_or(0);
    let min_y = cells.iter().map(|c| c.1).min().unwrap_or(0);
    let cols = cells
        .iter()
        .map(|c| (c.0 - min_x) as usize + 1)
        .max()
        .unwrap_or(0);
    let rows = cells
        .iter()
        .map(|c| (c.1 - min_y) as usize + 1)
        .max()
        .unwrap_or(0);
    let sizes: Vec<(f64, f64)> = chart
        .symbols
        .iter()
        .map(|s| symbol_size(s, font_size))
        .collect();
    let mut col_w = vec![0.0f64; cols];
    let mut row_h = vec![0.0f64; rows];
    for (i, c) in cells.iter().enumerate() {
        let (col, row) = ((c.0 - min_x) as usize, (c.1 - min_y) as usize);
        col_w[col] = col_w[col].max(sizes[i].0);
        row_h[row] = row_h[row].max(sizes[i].1);
    }
    let offsets = |sizes: &[f64], gap: f64| -> Vec<f64> {
        let mut acc = 0.0;
        sizes
            .iter()
            .map(|s| {
                let centre = acc + s / 2.0;
                acc += s + gap;
                centre
            })
            .collect()
    };
    let col_x = offsets(&col_w, H_GAP);
    let row_y = offsets(&row_h, V_GAP);
    let mut symbols: Vec<PlacedSymbol> = cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (column, row) = ((c.0 - min_x) as usize, (c.1 - min_y) as usize);
            PlacedSymbol {
                symbol: i,
                column,
                row,
                cx: col_x[column],
                cy: row_y[row],
                width: sizes[i].0,
                height: sizes[i].1,
            }
        })
        .collect();
    let mut routed: Vec<RoutedConnection> = chart
        .connections
        .iter()
        .enumerate()
        .map(|(i, c)| RoutedConnection {
            connection: i,
            points: route(&symbols[c.from], &symbols[c.to], c.direction()),
        })
        .collect();
    // Shift everything so the bounding box starts at the margin.
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for s in &symbols {
        x0 = x0.min(s.cx - s.width / 2.0);
        x1 = x1.max(s.cx + s.width / 2.0);
        y0 = y0.min(s.cy - s.height / 2.0);
        y1 = y1.max(s.cy + s.height / 2.0);
    }
    for r in &routed {
        for &(x, y) in &r.points {
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    if symbols.is_empty() {
        (x0, y0, x1, y1) = (0.0, 0.0, 0.0, 0.0);
    }
    // Room for branch labels next to the condition exits.
    let label_room = font_size * 2.0;
    let (dx, dy) = (MARGIN - x0 + label_room, MARGIN - y0);
    for s in &mut symbols {
        s.cx += dx;
        s.cy += dy;
    }
    for r in &mut routed {
        for p in &mut r.points {
            p.0 += dx;
            p.1 += dy;
        }
    }
    Ok(FlowLayout {
        symbols,
        connections: routed,
        width: x1 - x0 + 2.0 * MARGIN + 2.0 * label_room,
        height: y1 - y0 + 2.0 * MARGIN,
    })
}

fn anchor(s: &PlacedSymbol, side: Direction) -> (f64, f64) {
    match side {
        Direction::Top => (s.cx, s.cy - s.height / 2.0),
        Direction::Bottom => (s.cx, s.cy + s.height / 2.0),
        Direction::Left => (s.cx - s.width / 2.0, s.cy),
        Direction::Right => (s.cx + s.width / 2.0, s.cy),
    }
}

fn route(from: &PlacedSymbol, to: &PlacedSymbol, dir: Direction) -> Vec<(f64, f64)> {
    let p0 = anchor(from, dir);
    let (ux, uy) = dir.unit();
    if from.symbol == to.symbol {
        // Self loop around the exit side.
        let p1 = (p0.0 + ux * STUB, p0.1 + uy * STUB);
        let side = match dir {
            Direction::Top | Direction::Bottom => Direction::Right,
            Direction::Left | Direction::Right => Direction::Top,
        };
        let pn = anchor(to, side);
        let (sx, sy) = side.unit();
        let q = (pn.0 + sx * STUB, pn.1 + sy * STUB);
        return simplify(vec![p0, p1, (q.0.max(p1.0), p1.1.min(q.1)), q, pn]);
    }
    // Side of the target the connection enters: the opposite side when the
    // target lies further in the exit direction, otherwise the side facing
    // the source across the exit direction.
    let vertical = matches!(dir, Direction::Top | Direction::Bottom);
    let beyond = match dir {
        Direction::Bottom => to.row > from.row,
        Direction::Top => to.row < from.row,
        Direction::Right => to.column > from.column,
        Direction::Left => to.column < from.column,
    };
    let enter = if beyond {
        dir.opposite()
    } else if vertical {
        if to.column > from.column {
            Direction::Left
        } else {
            Direction::Right
        }
    } else if to.row > from.row {
        Direction::Top
    } else {
        Direction::Bottom
    };
    let pn = anchor(to, enter);
    let aligned = if vertical {
        (p0.0 - pn.0).abs() < 0.5
    } else {
        (p0.1 - pn.1).abs() < 0.5
    };
    if beyond && aligned {
        return vec![p0, pn];
    }
    let p1 = (p0.0 + ux * STUB, p0.1 + uy * STUB);
    let (ex, ey) = enter.unit();
    let mut q = (pn.0 + ex * STUB, pn.1 + ey * STUB);
    // Loops back into the same column / row detour around both shapes.
    if !beyond && vertical && to.column == from.column {
        q.0 = q.0.max(from.cx + from.width / 2.0 + STUB);
    }
    if !beyond && !vertical && to.row == from.row {
        q.1 = if enter == Direction::Bottom {
            q.1.max(from.cy + from.height / 2.0 + STUB)
        } else {
            q.1.min(from.cy - from.height / 2.0 - STUB)
        };
    }
    let corner = if vertical { (q.0, p1.1) } else { (p1.0, q.1) };
    let entry = if matches!(enter, Direction::Top | Direction::Bottom) {
        (pn.0, q.1)
    } else {
        (q.0, pn.1)
    };
    simplify(vec![p0, p1, corner, q, entry, pn])
}

/// Removes duplicate and collinear interior points.
fn simplify(points: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        if out
            .last()
            .is_some_and(|l| (l.0 - p.0).abs() < 1e-9 && (l.1 - p.1).abs() < 1e-9)
        {
            continue;
        }
        if out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let collinear = ((a.0 - b.0).abs() < 1e-9 && (b.0 - p.0).abs() < 1e-9)
                || ((a.1 - b.1).abs() < 1e-9 && (b.1 - p.1).abs() < 1e-9);
            if collinear {
                out.pop();
            }
        }
        out.push(p);
    }
    out
}

pub(crate) fn render(
    source: &str,
    options: &DiagramOptions,
    budget: &DiagramBudget,
    checkpoint: &Checkpoint<'_>,
) -> Result<String, DiagramError> {
    let chart = parse_checked(source, budget, Some(checkpoint))?;
    if chart.symbols.is_empty() {
        return Err(DiagramError::Syntax {
            message: "flow has no symbols".into(),
            location: None,
        });
    }
    let font_size = options.font_size;
    let layout = layout_checked(&chart, font_size, Some(checkpoint))?;
    checkpoint.check()?;
    let palette = Palette::new(options.dark);
    let id = super::sequence::safe_id(options.diagram_id.as_deref(), "sumi-flow");
    let mut out = String::new();
    open_svg(
        &mut out,
        &id,
        (layout.width, layout.height),
        (&options.font_family, font_size),
        palette,
        &format!(
            "Flow chart with {} symbols and {} connections",
            chart.symbols.len(),
            chart.connections.len()
        ),
    );
    let _ = write!(
        out,
        r#"<defs><marker id="{id}-arrow" viewBox="0 0 10 10" refX="10" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse"><path d="M0 0L10 5L0 10Z" fill="{s}" stroke="none"/></marker></defs>"#,
        s = palette.stroke
    );
    for (i, r) in layout.connections.iter().enumerate() {
        let c = &chart.connections[i];
        let stroke = c.stroke.as_deref().unwrap_or(palette.stroke);
        let width = c.stroke_width.unwrap_or(1.5);
        let mut d = String::new();
        for (k, p) in r.points.iter().enumerate() {
            let _ = write!(
                d,
                "{}{} {}",
                if k == 0 { 'M' } else { 'L' },
                num(p.0),
                num(p.1)
            );
        }
        let _ = write!(
            out,
            r##"<path class="flow-edge" d="{d}" fill="none" stroke="{}" stroke-width="{}" marker-end="url(#{id}-arrow)"/>"##,
            escape_text(stroke),
            num(width)
        );
        let label = match c.branch {
            Branch::Yes => Some("yes"),
            Branch::No => Some("no"),
            _ => None,
        };
        if let (Some(label), Some(&(x, y))) = (label, r.points.first()) {
            let (ux, uy) = c.direction().unit();
            let (lx, ly, anchor) = if uy != 0.0 {
                (x + 4.0, y + uy * font_size * 0.6, "start")
            } else {
                (
                    x + ux * 4.0,
                    y - font_size * 0.7,
                    if ux > 0.0 { "start" } else { "end" },
                )
            };
            write_text_anchored(
                &mut out,
                &[label.to_owned()],
                lx,
                ly,
                font_size * 0.9,
                anchor,
            );
        }
    }
    for placed in &layout.symbols {
        let symbol = &chart.symbols[placed.symbol];
        let (cx, cy, w, h) = (placed.cx, placed.cy, placed.width, placed.height);
        let (x, y) = (cx - w / 2.0, cy - h / 2.0);
        let style = format!(
            r#"fill="{}" stroke="{}" stroke-width="1.5""#,
            palette.fill, palette.stroke
        );
        out.push_str(r#"<g class="flow-symbol">"#);
        match symbol.kind {
            SymbolKind::Start | SymbolKind::End => {
                let _ = write!(
                    out,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="20" ry="20" {style}/>"#,
                    num(x),
                    num(y),
                    num(w),
                    num(h)
                );
            }
            SymbolKind::Operation | SymbolKind::Parallel => {
                let _ = write!(
                    out,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" {style}/>"#,
                    num(x),
                    num(y),
                    num(w),
                    num(h)
                );
            }
            SymbolKind::Subroutine => {
                let _ = write!(
                    out,
                    r#"<rect x="{}" y="{}" width="{}" height="{}" {style}/><path d="M{} {}V{}M{} {}V{}" fill="none" stroke="{}" stroke-width="1.5"/>"#,
                    num(x),
                    num(y),
                    num(w),
                    num(h),
                    num(x + 8.0),
                    num(y),
                    num(y + h),
                    num(x + w - 8.0),
                    num(y),
                    num(y + h),
                    palette.stroke
                );
            }
            SymbolKind::InputOutput => {
                let k = 10.0;
                let _ = write!(
                    out,
                    r#"<path d="M{} {}L{} {}L{} {}L{} {}Z" {style}/>"#,
                    num(x + k),
                    num(y),
                    num(x + w),
                    num(y),
                    num(x + w - k),
                    num(y + h),
                    num(x),
                    num(y + h)
                );
            }
            SymbolKind::Condition => {
                let _ = write!(
                    out,
                    r#"<path d="M{} {}L{} {}L{} {}L{} {}Z" {style}/>"#,
                    num(cx),
                    num(y),
                    num(x + w),
                    num(cy),
                    num(cx),
                    num(y + h),
                    num(x),
                    num(cy)
                );
            }
        }
        write_text(&mut out, &label_lines(&symbol.text), cx, cy, font_size);
        out.push_str("</g>");
    }
    out.push_str("</svg>");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(s: &str) -> FlowChart {
        parse(s, &DiagramBudget::default()).unwrap_or_else(|e| panic!("{e:?}"))
    }

    #[test]
    fn parses_definitions_and_connections() {
        let chart = parse_ok(
            "st=>start: Start|past:>http://x[blank]\nop=>operation: Do\nit\ncond=>condition: OK?\ne=>end: End\n\nst->op->cond\ncond(yes)->e\ncond(no, left)->op\n",
        );
        let keys: Vec<_> = chart.symbols.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["st", "op", "cond", "e"]);
        assert_eq!(chart.symbols[0].text, "Start");
        assert_eq!(chart.symbols[1].text, "Do\nit");
        assert_eq!(chart.symbols[2].kind, SymbolKind::Condition);
        let edges: Vec<_> = chart
            .connections
            .iter()
            .map(|c| (c.from, c.branch, c.to, c.direction()))
            .collect();
        assert_eq!(
            edges,
            [
                (0, Branch::Next, 1, Direction::Bottom),
                (1, Branch::Next, 2, Direction::Bottom),
                (2, Branch::Yes, 3, Direction::Bottom),
                (2, Branch::No, 1, Direction::Left),
            ]
        );
    }

    #[test]
    fn true_false_alias_yes_no_and_later_connection_wins() {
        let chart = parse_ok(
            "c=>condition: c\na=>operation: a\nb=>operation: b\nc(true)->a\nc(false)->a\nc(no)->b",
        );
        let edges: Vec<_> = chart.connections.iter().map(|c| (c.branch, c.to)).collect();
        assert_eq!(edges, [(Branch::Yes, 1), (Branch::No, 2)]);
    }

    #[test]
    fn line_style() {
        let chart =
            parse_ok("a=>start: a\nb=>end: b\na->b\na@>b({\"stroke\":\"Red\",\"stroke-width\":3})");
        assert_eq!(chart.connections[0].stroke.as_deref(), Some("Red"));
        assert_eq!(chart.connections[0].stroke_width, Some(3.0));
        let chart = parse_ok("a=>start: a\nb=>end: b\na->b\na@>b({\"stroke\":\"url(x)\"})");
        assert_eq!(chart.connections[0].stroke, None);
    }

    #[test]
    fn errors_have_line_locations() {
        let err = parse("a=>start: a\nb=>blob: b", &DiagramBudget::default()).unwrap_err();
        match err {
            DiagramError::Syntax { location, message } => {
                assert!(message.contains("blob"), "{message}");
                assert_eq!(location.map(|l| (l.line, l.column)), Some((2, 1)));
            }
            other => panic!("{other:?}"),
        }
        let err = parse("a=>start: a\n\na->zz", &DiagramBudget::default()).unwrap_err();
        assert!(
            matches!(&err, DiagramError::Syntax { location: Some(l), .. } if l.line == 3),
            "{err:?}"
        );
        let err = parse(
            "c=>condition: c\na=>end: a\nc->a",
            &DiagramBudget::default(),
        )
        .unwrap_err();
        assert!(matches!(err, DiagramError::Syntax { .. }));
    }

    #[test]
    fn condition_branches_place_yes_below_and_no_right() {
        let chart = parse_ok(
            "st=>start: S\nc=>condition: C?\ny=>operation: Y\nn=>operation: N\nst->c\nc(yes)->y\nc(no)->n",
        );
        let l = layout(&chart, 14.0);
        let cell = |i: usize| (l.symbols[i].column, l.symbols[i].row);
        assert_eq!(cell(0), (0, 0));
        assert_eq!(cell(1), (0, 1));
        assert_eq!(cell(2), (0, 2));
        assert_eq!(cell(3), (1, 1));
        assert!(l.symbols[3].cx > l.symbols[1].cx);
        assert!(l.symbols[2].cy > l.symbols[1].cy);
    }
}
