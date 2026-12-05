//! `sequence` fences: a native port of the js-sequence-diagrams syntax
//! ([A4](../../../../docs/architecture.md#a4)) with its `simple` and `hand`
//! themes (`diagram.sequenceTheme`).
//!
//! Syntax (keywords are case-insensitive; one statement per line):
//!
//! ```text
//! # comment
//! Title: Here is a title
//! participant Alice Long Name as A
//! participant "B"
//! A->B: solid line, filled arrow
//! B-->C: dashed line
//! C->>D: open arrow
//! D-->>A: dashed line, open arrow
//! A->A: self message
//! Note left of A: note
//! Note right of A: note
//! Note over A: note
//! Note over A,B: note\nover two
//! ```
//!
//! `\n` in a message or note starts a new line. Participants appear in order
//! of first mention. Layout follows js-sequence-diagrams: participant
//! spacing grows to fit every message and note between them, messages stack
//! top to bottom in source order, and participants are drawn above and
//! below their lifelines.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::geometry::{
    Palette, Pen, Rng, label_lines, open_svg, text_block, write_text, write_text_anchored,
};
use super::{Checkpoint, DiagramBudget, DiagramError, DiagramOptions, SourceLocation};

/// Line style of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    /// `-`: solid.
    Solid,
    /// `--`: dashed.
    Dashed,
}

/// Arrowhead of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowStyle {
    /// `>`: filled.
    Filled,
    /// `>>`: open.
    Open,
}

/// Placement of a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotePlacement {
    /// `left of A`.
    LeftOf,
    /// `right of A`.
    RightOf,
    /// `over A` or `over A,B`.
    Over,
}

/// A participant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// The name used in statements (the alias when one is given).
    pub alias: String,
    /// Display name.
    pub name: String,
}

/// One statement in the diagram body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    /// A message between participants (indices into
    /// [`SequenceDiagram::participants`]).
    Message {
        /// Sender.
        from: usize,
        /// Receiver.
        to: usize,
        /// Line style.
        line: LineStyle,
        /// Arrowhead.
        arrow: ArrowStyle,
        /// Message text.
        text: String,
    },
    /// A note.
    Note {
        /// Placement.
        placement: NotePlacement,
        /// First participant.
        first: usize,
        /// Last participant (same as `first` unless `over A,B`).
        last: usize,
        /// Note text.
        text: String,
    },
}

/// A parsed sequence diagram.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SequenceDiagram {
    /// Optional title.
    pub title: Option<String>,
    /// Participants in order of first mention.
    pub participants: Vec<Participant>,
    /// Messages and notes in source order.
    pub statements: Vec<Statement>,
}

impl SequenceDiagram {
    fn participant(&mut self, raw: &str) -> usize {
        let raw = unquote(raw.trim());
        if let Some(i) = self.participants.iter().position(|p| p.alias == raw) {
            return i;
        }
        self.participants.push(Participant {
            alias: raw.to_owned(),
            name: raw.to_owned(),
        });
        self.participants.len() - 1
    }
}

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s)
}

fn unescape(s: &str) -> String {
    s.trim().replace("\\n", "\n")
}

fn strip_keyword<'a>(s: &'a str, keyword: &str) -> Option<&'a str> {
    let head = s.get(..keyword.len())?;
    if !head.eq_ignore_ascii_case(keyword) {
        return None;
    }
    let rest = &s[keyword.len()..];
    // Keywords must end at a word boundary.
    if rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        return None;
    }
    Some(rest)
}

/// Parses `sequence` source.
///
/// # Errors
///
/// [`DiagramError::Syntax`] pointing at the first line that is not a valid
/// statement, or [`DiagramError::TooLarge`] when the element budget is
/// exceeded.
pub fn parse(source: &str, budget: &DiagramBudget) -> Result<SequenceDiagram, DiagramError> {
    parse_checked(source, budget, None)
}

fn parse_checked(
    source: &str,
    budget: &DiagramBudget,
    checkpoint: Option<&Checkpoint<'_>>,
) -> Result<SequenceDiagram, DiagramError> {
    let mut diagram = SequenceDiagram::default();
    let mut offset = 0;
    for (index, raw) in source.split('\n').enumerate() {
        let line_start = offset;
        offset += raw.len() + 1;
        if let Some(cp) = checkpoint {
            cp.check()?;
        }
        let line = raw.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let error = |message: String| {
            let lead = raw.len() - raw.trim_start().len();
            let loc = SourceLocation::from_byte_range(
                source,
                line_start + lead,
                line_start + raw.trim_end().len(),
            );
            debug_assert_eq!(loc.line, index + 1);
            DiagramError::Syntax {
                message,
                location: Some(loc),
            }
        };
        if let Some(rest) = strip_keyword(line, "title") {
            let text = rest
                .trim_start()
                .strip_prefix(':')
                .ok_or_else(|| error("expected `:` after `title`".into()))?;
            diagram.title = Some(unescape(text));
        } else if let Some(rest) = strip_keyword(line, "participant") {
            let rest = rest.trim();
            if rest.is_empty() {
                return Err(error("expected a participant name".into()));
            }
            // `participant Long Name as A`.
            let (name, alias) = match rest.rsplit_once(" as ") {
                Some((name, alias)) if !alias.trim().contains(char::is_whitespace) => {
                    (unquote(name.trim()), unquote(alias.trim()))
                }
                _ => (unquote(rest), unquote(rest)),
            };
            if let Some(p) = diagram.participants.iter_mut().find(|p| p.alias == alias) {
                p.name = unescape(name);
            } else {
                diagram.participants.push(Participant {
                    alias: alias.to_owned(),
                    name: unescape(name),
                });
            }
        } else if let Some(rest) = strip_keyword(line, "note") {
            let rest = rest.trim_start();
            let (placement, rest) = if let Some(r) = strip_keyword(rest, "left of") {
                (NotePlacement::LeftOf, r)
            } else if let Some(r) = strip_keyword(rest, "right of") {
                (NotePlacement::RightOf, r)
            } else if let Some(r) = strip_keyword(rest, "over") {
                (NotePlacement::Over, r)
            } else {
                return Err(error(
                    "expected `left of`, `right of` or `over` after `note`".into(),
                ));
            };
            let (actors, text) = rest
                .split_once(':')
                .ok_or_else(|| error("expected `:` and the note text".into()))?;
            let names: Vec<&str> = actors.split(',').map(str::trim).collect();
            let valid = match names[..] {
                [a] => !a.is_empty(),
                [a, b] => placement == NotePlacement::Over && !a.is_empty() && !b.is_empty(),
                _ => false,
            };
            if !valid {
                return Err(error("invalid participants for a note".into()));
            }
            let first = diagram.participant(names[0]);
            let last = names.get(1).map_or(first, |b| diagram.participant(b));
            diagram.statements.push(Statement::Note {
                placement,
                first: first.min(last),
                last: first.max(last),
                text: unescape(text),
            });
        } else {
            let arrow_at = line
                .find('-')
                .ok_or_else(|| error(format!("unrecognized statement `{line}`")))?;
            let from = &line[..arrow_at];
            let rest = &line[arrow_at..];
            let (line_style, rest) = match rest.strip_prefix("--") {
                Some(r) => (LineStyle::Dashed, r),
                None => (LineStyle::Solid, &rest[1..]),
            };
            let (arrow, rest) = match rest.strip_prefix(">>") {
                Some(r) => (ArrowStyle::Open, r),
                None => match rest.strip_prefix('>') {
                    Some(r) => (ArrowStyle::Filled, r),
                    None => return Err(error("expected `>` or `>>` in the arrow".into())),
                },
            };
            let (to, text) = rest
                .split_once(':')
                .ok_or_else(|| error("expected `:` and the message text".into()))?;
            let invalid = |s: &str| s.trim().is_empty() || s.contains(['>', ',']);
            if invalid(from) || invalid(to) || to.contains('-') {
                return Err(error("invalid participant name in message".into()));
            }
            let from = diagram.participant(from);
            let to = diagram.participant(to);
            diagram.statements.push(Statement::Message {
                from,
                to,
                line: line_style,
                arrow,
                text: unescape(text),
            });
        }
        let elements = diagram.participants.len() + diagram.statements.len();
        if elements > budget.max_elements {
            return Err(DiagramError::TooLarge {
                limit: "max_elements",
                actual: elements as u64,
                maximum: budget.max_elements as u64,
            });
        }
    }
    Ok(diagram)
}

// js-sequence-diagrams layout constants.
const DIAGRAM_MARGIN: f64 = 10.0;
const ACTOR_MARGIN: f64 = 10.0;
const ACTOR_PADDING: f64 = 10.0;
const SIGNAL_MARGIN: f64 = 5.0;
const SIGNAL_PADDING: f64 = 5.0;
const NOTE_MARGIN: f64 = 10.0;
const NOTE_PADDING: f64 = 5.0;
const NOTE_OVERLAP: f64 = 15.0;
const TITLE_MARGIN: f64 = 0.0;
const TITLE_PADDING: f64 = 5.0;
const SELF_SIGNAL_WIDTH: f64 = 20.0;

/// A laid out participant.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedParticipant {
    /// Left edge of the participant box.
    pub x: f64,
    /// Box width.
    pub width: f64,
    /// Box height.
    pub height: f64,
    /// Lifeline x.
    pub lifeline_x: f64,
}

/// A laid out statement.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedStatement {
    /// Top of the statement's row.
    pub y: f64,
    /// Row height.
    pub height: f64,
    /// Width of the text box.
    pub width: f64,
}

/// The deterministic layout of a [`SequenceDiagram`].
#[derive(Debug, Clone, PartialEq)]
pub struct SequenceLayout {
    /// Participants in order.
    pub participants: Vec<PlacedParticipant>,
    /// Statements in order.
    pub statements: Vec<PlacedStatement>,
    /// Top of the upper participant boxes.
    pub actors_top: f64,
    /// Top of the lower participant boxes.
    pub actors_bottom_top: f64,
    /// Title box `(x, y, width, height)`, if any.
    pub title: Option<(f64, f64, f64, f64)>,
    /// Total width.
    pub width: f64,
    /// Total height.
    pub height: f64,
}

/// Lays out a parsed diagram.
#[must_use]
pub fn layout(diagram: &SequenceDiagram, font_size: f64) -> SequenceLayout {
    let n = diagram.participants.len();
    let mut actors: Vec<PlacedParticipant> = diagram
        .participants
        .iter()
        .map(|p| {
            let (w, h) = text_block(&label_lines(&p.name), font_size);
            PlacedParticipant {
                x: 0.0,
                width: w + 2.0 * (ACTOR_PADDING + ACTOR_MARGIN),
                height: h + 2.0 * (ACTOR_PADDING + ACTOR_MARGIN),
                lifeline_x: 0.0,
            }
        })
        .collect();
    let actors_height = actors.iter().map(|a| a.height).fold(0.0, f64::max);
    // distances[a][b] = minimum distance between the centres of a and b.
    let mut distances: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n];
    let mut padding_right = vec![0.0f64; n];
    let mut min_x = vec![0.0f64; n];
    let mut ensure = |a: isize, b: usize, d: f64| {
        if a < 0 {
            if b < n {
                min_x[b] = min_x[b].max(d - actors[b].width / 2.0);
            }
        } else if b >= n {
            let a = a as usize;
            padding_right[a] = padding_right[a].max(d);
        } else {
            let e = distances[a as usize].entry(b).or_insert(0.0);
            *e = e.max(d);
        }
    };
    let mut statements = Vec::with_capacity(diagram.statements.len());
    for s in &diagram.statements {
        match s {
            Statement::Message { from, to, text, .. } => {
                let (tw, th) = text_block(&label_lines(text), font_size);
                let mut width = tw + 2.0 * (SIGNAL_MARGIN + SIGNAL_PADDING);
                let height = th + 2.0 * (SIGNAL_MARGIN + SIGNAL_PADDING);
                if from == to {
                    width += SELF_SIGNAL_WIDTH;
                    ensure(*from as isize, from + 1, width);
                } else {
                    ensure(*from.min(to) as isize, *from.max(to), width);
                }
                statements.push(PlacedStatement {
                    y: 0.0,
                    height,
                    width,
                });
            }
            Statement::Note {
                placement,
                first,
                last,
                text,
            } => {
                let (tw, th) = text_block(&label_lines(text), font_size);
                let width = tw + 2.0 * (NOTE_MARGIN + NOTE_PADDING);
                let height = th + 2.0 * (NOTE_MARGIN + NOTE_PADDING);
                let extra = 2.0 * NOTE_OVERLAP;
                let a = *first as isize;
                match placement {
                    NotePlacement::LeftOf => ensure(a - 1, *first, width + extra),
                    NotePlacement::RightOf => ensure(a, first + 1, width + extra),
                    NotePlacement::Over if first == last => {
                        ensure(a - 1, *first, width / 2.0);
                        ensure(a, first + 1, width / 2.0);
                    }
                    NotePlacement::Over => {
                        ensure(a - 1, *first, width / 2.0);
                        ensure(*last as isize, last + 1, width / 2.0);
                    }
                }
                statements.push(PlacedStatement {
                    y: 0.0,
                    height,
                    width,
                });
            }
        }
    }
    // Resolve x positions left to right.
    let mut cursor = 0.0f64;
    for i in 0..n {
        actors[i].x = actors[i].x.max(cursor).max(min_x[i]);
        let a = actors[i].clone();
        for (&b, &d) in &distances[i] {
            let bw = actors[b].width;
            actors[b].x = actors[b].x.max(a.x + a.width / 2.0 + d - bw / 2.0);
        }
        cursor = a.x + a.width + padding_right[i];
    }
    let mut width = cursor;
    // Title.
    let mut y = DIAGRAM_MARGIN;
    let title = diagram.title.as_ref().map(|t| {
        let (tw, th) = text_block(&label_lines(t), font_size);
        let w = tw + 2.0 * (TITLE_PADDING + TITLE_MARGIN);
        let h = th + 2.0 * (TITLE_PADDING + TITLE_MARGIN);
        width = width.max(w);
        let rect = (DIAGRAM_MARGIN, y, w, h);
        y += h + DIAGRAM_MARGIN;
        rect
    });
    let actors_top = y;
    let mut row = actors_top + actors_height;
    for s in &mut statements {
        s.y = row;
        row += s.height;
    }
    let actors_bottom_top = row;
    for a in &mut actors {
        a.x += DIAGRAM_MARGIN;
        a.lifeline_x = a.x + a.width / 2.0;
    }
    SequenceLayout {
        participants: actors,
        statements,
        actors_top,
        actors_bottom_top,
        title,
        width: width + 2.0 * DIAGRAM_MARGIN,
        height: actors_bottom_top + actors_height + DIAGRAM_MARGIN,
    }
}

/// Restricts a caller-supplied diagram id to `[A-Za-z0-9_-]`.
pub(crate) fn safe_id(id: Option<&str>, fallback: &str) -> String {
    let id: String = id
        .unwrap_or(fallback)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if id.is_empty() || id.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
        format!("d{id}")
    } else {
        id
    }
}

pub(crate) fn render(
    source: &str,
    options: &DiagramOptions,
    budget: &DiagramBudget,
    checkpoint: &Checkpoint<'_>,
) -> Result<String, DiagramError> {
    let diagram = parse_checked(source, budget, Some(checkpoint))?;
    if diagram.participants.is_empty() {
        return Err(DiagramError::Syntax {
            message: "sequence has no participants".into(),
            location: None,
        });
    }
    let hand = options.tokens.sequence_theme == sumi_theme::SequenceTheme::Hand;
    let font_size = options.font_size;
    let layout = layout(&diagram, font_size);
    checkpoint.check()?;
    let palette = Palette::new(options.dark);
    let id = safe_id(options.diagram_id.as_deref(), "sumi-sequence");
    let mut pen = if hand {
        Pen::Hand(Rng::seeded(source))
    } else {
        Pen::Plain
    };
    let font_family = if hand {
        "'Segoe Print', 'Comic Sans MS', 'Comic Neue', cursive".to_owned()
    } else {
        options.font_family.clone()
    };
    let mut out = String::new();
    open_svg(
        &mut out,
        &id,
        (layout.width, layout.height),
        (&font_family, font_size),
        palette,
        &format!(
            "Sequence diagram with {} participants and {} messages",
            diagram.participants.len(),
            diagram
                .statements
                .iter()
                .filter(|s| matches!(s, Statement::Message { .. }))
                .count()
        ),
    );
    let s = palette.stroke;
    let _ = write!(
        out,
        r#"<defs><marker id="{id}-filled" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse"><path d="M0 0L10 5L0 10Z" fill="{s}" stroke="none"/></marker><marker id="{id}-open" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse"><path d="M0 0L10 5L0 10" fill="none" stroke="{s}" stroke-width="1.5"/></marker></defs>"#,
    );
    let shape = |out: &mut String, d: &str, fill: &str, class: &str| {
        let _ = write!(
            out,
            r#"<path class="{class}" d="{d}" fill="{fill}" stroke="{s}" stroke-width="{}"/>"#,
            if hand { "2" } else { "1.5" }
        );
    };
    if let (Some((x, y, w, h)), Some(title)) = (layout.title, &diagram.title) {
        let d = pen.rect(x, y, w, h);
        shape(&mut out, &d, palette.fill, "title");
        write_text(
            &mut out,
            &label_lines(title),
            x + w / 2.0,
            y + h / 2.0,
            font_size,
        );
    }
    // Lifelines, then boxes on top.
    let actors_height = layout
        .participants
        .iter()
        .map(|a| a.height)
        .fold(0.0, f64::max);
    for a in &layout.participants {
        let d = pen.line(
            a.lifeline_x,
            layout.actors_top + actors_height - ACTOR_MARGIN,
            a.lifeline_x,
            layout.actors_bottom_top + ACTOR_MARGIN,
        );
        shape(&mut out, &d, "none", "lifeline");
    }
    for (p, a) in diagram.participants.iter().zip(&layout.participants) {
        for top in [layout.actors_top, layout.actors_bottom_top] {
            let (x, y) = (a.x + ACTOR_MARGIN, top + ACTOR_MARGIN);
            let (w, h) = (a.width - 2.0 * ACTOR_MARGIN, a.height - 2.0 * ACTOR_MARGIN);
            let d = pen.rect(x, y, w, h);
            shape(&mut out, &d, palette.fill, "actor");
            write_text(
                &mut out,
                &label_lines(&p.name),
                a.lifeline_x,
                y + h / 2.0,
                font_size,
            );
        }
    }
    for (index, (st, placed)) in diagram
        .statements
        .iter()
        .zip(&layout.statements)
        .enumerate()
    {
        if index % 64 == 0 {
            checkpoint.check()?;
        }
        match st {
            Statement::Message {
                from,
                to,
                line,
                arrow,
                text,
            } => {
                let lines = label_lines(text);
                let ax = layout.participants[*from].lifeline_x;
                let bx = layout.participants[*to].lifeline_x;
                let marker = match arrow {
                    ArrowStyle::Filled => "filled",
                    ArrowStyle::Open => "open",
                };
                let dash = match line {
                    LineStyle::Dashed => r#" stroke-dasharray="6 3""#,
                    LineStyle::Solid => "",
                };
                let class = match line {
                    LineStyle::Dashed => "message dashed",
                    LineStyle::Solid => "message",
                };
                if from == to {
                    let top = placed.y + SIGNAL_MARGIN;
                    let bottom = placed.y + placed.height - SIGNAL_MARGIN;
                    let right = ax + SELF_SIGNAL_WIDTH + SIGNAL_PADDING;
                    let d = pen.polyline(&[(ax, top), (right, top), (right, bottom), (ax, bottom)]);
                    let _ = write!(
                        out,
                        r##"<path class="{class}" d="{d}" fill="none" stroke="{s}" stroke-width="1.5"{dash} marker-end="url(#{id}-{marker})"/>"##
                    );
                    write_text_anchored(
                        &mut out,
                        &lines,
                        right + SIGNAL_PADDING,
                        (top + bottom) / 2.0,
                        font_size,
                        "start",
                    );
                } else {
                    let y = placed.y + placed.height - SIGNAL_MARGIN;
                    let d = pen.line(ax, y, bx, y);
                    let _ = write!(
                        out,
                        r##"<path class="{class}" d="{d}" fill="none" stroke="{s}" stroke-width="1.5"{dash} marker-end="url(#{id}-{marker})"/>"##
                    );
                    let text_h = placed.height - 2.0 * (SIGNAL_MARGIN + SIGNAL_PADDING);
                    write_text(
                        &mut out,
                        &lines,
                        (ax + bx) / 2.0,
                        y - SIGNAL_PADDING - text_h / 2.0,
                        font_size,
                    );
                }
            }
            Statement::Note {
                placement,
                first,
                last,
                text,
            } => {
                let a = &layout.participants[*first];
                let b = &layout.participants[*last];
                let w = placed.width - 2.0 * NOTE_MARGIN;
                let h = placed.height - 2.0 * NOTE_MARGIN;
                let x = match placement {
                    NotePlacement::LeftOf => a.lifeline_x - NOTE_OVERLAP - w,
                    NotePlacement::RightOf => a.lifeline_x + NOTE_OVERLAP,
                    NotePlacement::Over if first == last => a.lifeline_x - w / 2.0,
                    NotePlacement::Over => {
                        let span = b.lifeline_x - a.lifeline_x + 2.0 * NOTE_OVERLAP;
                        let cx = (a.lifeline_x + b.lifeline_x) / 2.0;
                        cx - span.max(w) / 2.0
                    }
                };
                let w = match placement {
                    NotePlacement::Over if first != last => {
                        (b.lifeline_x - a.lifeline_x + 2.0 * NOTE_OVERLAP).max(w)
                    }
                    _ => w,
                };
                let y = placed.y + NOTE_MARGIN;
                let fold = 8.0;
                let d = pen.polygon(&[
                    (x, y),
                    (x + w - fold, y),
                    (x + w, y + fold),
                    (x + w, y + h),
                    (x, y + h),
                ]);
                shape(&mut out, &d, palette.note_fill, "note");
                let d = pen.polyline(&[
                    (x + w - fold, y),
                    (x + w - fold, y + fold),
                    (x + w, y + fold),
                ]);
                shape(&mut out, &d, "none", "note-fold");
                write_text(
                    &mut out,
                    &label_lines(text),
                    x + w / 2.0,
                    y + h / 2.0,
                    font_size,
                );
            }
        }
    }
    out.push_str("</svg>");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(s: &str) -> SequenceDiagram {
        parse(s, &DiagramBudget::default()).unwrap_or_else(|e| panic!("{e:?}"))
    }

    #[test]
    fn parses_all_statement_kinds() {
        let d = parse_ok(
            "# comment\nTitle: Hello\nparticipant Alice Smith as A\nparticipant \"B\"\nA->B: solid\nB-->C: dashed\nC->>D: open\nD-->>A: dashed open\nA->A: self\nNote left of A: l\nnote RIGHT OF B: r\nNote over A: o\nNote over C,A: two\\nlines",
        );
        assert_eq!(d.title.as_deref(), Some("Hello"));
        let names: Vec<_> = d
            .participants
            .iter()
            .map(|p| (p.alias.as_str(), p.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [("A", "Alice Smith"), ("B", "B"), ("C", "C"), ("D", "D")]
        );
        assert_eq!(
            d.statements[0],
            Statement::Message {
                from: 0,
                to: 1,
                line: LineStyle::Solid,
                arrow: ArrowStyle::Filled,
                text: "solid".into()
            }
        );
        assert!(matches!(
            d.statements[1],
            Statement::Message {
                line: LineStyle::Dashed,
                arrow: ArrowStyle::Filled,
                ..
            }
        ));
        assert!(matches!(
            d.statements[2],
            Statement::Message {
                line: LineStyle::Solid,
                arrow: ArrowStyle::Open,
                ..
            }
        ));
        assert!(matches!(
            d.statements[3],
            Statement::Message {
                line: LineStyle::Dashed,
                arrow: ArrowStyle::Open,
                ..
            }
        ));
        assert!(matches!(
            d.statements[4],
            Statement::Message { from: 0, to: 0, .. }
        ));
        assert_eq!(
            d.statements[8],
            Statement::Note {
                placement: NotePlacement::Over,
                first: 0,
                last: 2,
                text: "two\nlines".into()
            }
        );
    }

    #[test]
    fn errors_point_at_the_line() {
        for (src, line) in [
            ("A->B: ok\nA B", 2),
            ("A->B: ok\n\nA->B no colon", 3),
            ("Note under A: x", 1),
            ("title no colon", 1),
            ("A-B: missing head", 1),
            ("Note left of A,B: x", 1),
        ] {
            match parse(src, &DiagramBudget::default()) {
                Err(DiagramError::Syntax {
                    location: Some(l), ..
                }) => assert_eq!(l.line, line, "{src}"),
                other => panic!("{src}: {other:?}"),
            }
        }
    }

    #[test]
    fn layout_orders_messages_and_spaces_participants() {
        let d = parse_ok("A->B: a very long message that needs room\nB-->A: pong");
        let l = layout(&d, 14.0);
        assert!(l.statements[0].y < l.statements[1].y);
        let gap = l.participants[1].lifeline_x - l.participants[0].lifeline_x;
        assert!(
            gap + 1e-9 >= l.statements[0].width,
            "{gap} {}",
            l.statements[0].width
        );
    }
}
