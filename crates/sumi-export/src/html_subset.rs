//! Converts the sanitized raw-HTML subset (produced by the renderer, A6)
//! into export-model blocks for the paged layout.

use sumi_syntax::Align;

use crate::ir::{Block, Inline, ListItem};
use crate::snapshot::HtmlNode;

const BLOCK_TAGS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "blockquote",
    "pre",
    "table",
    "hr",
    "figure",
    "figcaption",
    "details",
    "summary",
    "dl",
    "dt",
    "dd",
    "address",
    "center",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
];

fn is_block(n: &HtmlNode) -> bool {
    matches!(n, HtmlNode::Element { tag, .. } if BLOCK_TAGS.contains(&tag.as_str()))
}

fn collapse(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut ws = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !ws {
                o.push(' ');
            }
            ws = true;
        } else {
            o.push(c);
            ws = false;
        }
    }
    o
}

/// Text content of a node.
fn text_content(n: &HtmlNode) -> String {
    match n {
        HtmlNode::Text(t) => t.clone(),
        HtmlNode::Element { tag, children, .. } => {
            if tag == "br" {
                return "\n".into();
            }
            children.iter().map(text_content).collect()
        }
    }
}

fn flush(out: &mut Vec<Block>, inl: &mut Vec<Inline>) {
    let trimmed = inl
        .iter()
        .any(|i| !matches!(i, Inline::Text(t) if t.trim().is_empty()));
    if trimmed {
        out.push(Block::Paragraph(std::mem::take(inl)));
    }
    inl.clear();
}

/// Converts nodes into blocks; inline runs become paragraphs.
pub(crate) fn to_blocks(nodes: &[HtmlNode]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut inl = Vec::new();
    for n in nodes {
        if is_block(n) {
            flush(&mut out, &mut inl);
            block(n, &mut out);
        } else {
            inl.extend(inlines_of(n));
        }
    }
    flush(&mut out, &mut inl);
    out
}

fn block(n: &HtmlNode, out: &mut Vec<Block>) {
    let HtmlNode::Element { tag, children, .. } = n else {
        return;
    };
    match tag.as_str() {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = tag[1..].parse().unwrap_or(1);
            out.push(Block::Heading {
                level,
                anchor: String::new(),
                content: children.iter().flat_map(inlines_of).collect(),
            });
        }
        "ul" | "ol" => {
            let items = children
                .iter()
                .filter(|c| matches!(c, HtmlNode::Element { tag, .. } if tag == "li"))
                .map(|li| ListItem {
                    task: None,
                    blocks: match li {
                        HtmlNode::Element { children, .. } => to_blocks(children),
                        HtmlNode::Text(_) => Vec::new(),
                    },
                })
                .collect();
            out.push(Block::List {
                ordered: tag == "ol",
                start: n.attr("start").and_then(|s| s.parse().ok()).unwrap_or(1),
                tight: true,
                items,
            });
        }
        "blockquote" => out.push(Block::Quote(to_blocks(children))),
        "pre" => out.push(Block::Code {
            lang: String::new(),
            text: text_content(n).trim_end_matches('\n').to_owned(),
            highlight: None,
        }),
        "hr" => out.push(Block::Rule),
        "table" => out.push(table(n)),
        _ => {
            if children.iter().any(is_block) {
                out.extend(to_blocks(children));
            } else {
                let inl: Vec<Inline> = children.iter().flat_map(inlines_of).collect();
                let mut v = Vec::new();
                let mut inl = inl;
                flush(&mut v, &mut inl);
                out.extend(v);
            }
        }
    }
}

fn rows_of<'a>(n: &'a HtmlNode, out: &mut Vec<(&'a HtmlNode, bool)>, in_head: bool) {
    if let HtmlNode::Element { tag, children, .. } = n {
        match tag.as_str() {
            "tr" => out.push((n, in_head)),
            "thead" => children.iter().for_each(|c| rows_of(c, out, true)),
            _ => children.iter().for_each(|c| rows_of(c, out, in_head)),
        }
    }
}

fn table(n: &HtmlNode) -> Block {
    let mut rows = Vec::new();
    if let HtmlNode::Element { children, .. } = n {
        children.iter().for_each(|c| rows_of(c, &mut rows, false));
    }
    let mut header = Vec::new();
    let mut body = Vec::new();
    let mut aligns = Vec::new();
    for (i, (row, in_head)) in rows.iter().enumerate() {
        let HtmlNode::Element { children, .. } = row else {
            continue;
        };
        let cells: Vec<&HtmlNode> = children
            .iter()
            .filter(|c| matches!(c, HtmlNode::Element { tag, .. } if tag == "td" || tag == "th"))
            .collect();
        let is_head = *in_head
            || (i == 0
                && cells
                    .iter()
                    .all(|c| matches!(c, HtmlNode::Element { tag, .. } if tag == "th")));
        let content: Vec<Vec<Inline>> = cells
            .iter()
            .map(|c| match c {
                HtmlNode::Element { children, .. } => {
                    children.iter().flat_map(inlines_of).collect()
                }
                HtmlNode::Text(_) => Vec::new(),
            })
            .collect();
        if aligns.is_empty() {
            aligns = cells
                .iter()
                .map(|c| {
                    let a = c
                        .attr("align")
                        .map(str::to_owned)
                        .or_else(|| {
                            c.attr("style").and_then(|s| {
                                s.split(';').find_map(|d| {
                                    let (k, v) = d.split_once(':')?;
                                    (k.trim() == "text-align").then(|| v.trim().to_owned())
                                })
                            })
                        })
                        .unwrap_or_default();
                    match a.as_str() {
                        "left" => Align::Left,
                        "center" => Align::Center,
                        "right" => Align::Right,
                        _ => Align::None,
                    }
                })
                .collect();
        }
        if is_head && header.is_empty() && body.is_empty() {
            header = content;
        } else {
            body.push(content);
        }
    }
    Block::Table {
        aligns,
        header,
        rows: body,
    }
}

fn inlines_of(n: &HtmlNode) -> Vec<Inline> {
    match n {
        HtmlNode::Text(t) => vec![Inline::Text(collapse(t))],
        HtmlNode::Element { tag, children, .. } => {
            let inner = || children.iter().flat_map(inlines_of).collect::<Vec<_>>();
            match tag.as_str() {
                "b" | "strong" => vec![Inline::Strong(inner())],
                "i" | "em" | "cite" | "var" => vec![Inline::Emph(inner())],
                "u" | "ins" => vec![Inline::Underline(inner())],
                "s" | "del" | "strike" => vec![Inline::Strike(inner())],
                "mark" => vec![Inline::Highlight(inner())],
                "sub" => vec![Inline::Sub(inner())],
                "sup" => vec![Inline::Sup(inner())],
                "code" | "kbd" | "tt" | "samp" => vec![Inline::Code(text_content(n))],
                "br" => vec![Inline::HardBreak],
                "a" => vec![Inline::Link {
                    dest: n.attr("href").unwrap_or_default().to_owned(),
                    title: n.attr("title").unwrap_or_default().to_owned(),
                    content: inner(),
                }],
                "img" => vec![Inline::Image {
                    dest: n.attr("src").unwrap_or_default().to_owned(),
                    title: n.attr("title").unwrap_or_default().to_owned(),
                    alt: n.attr("alt").unwrap_or_default().to_owned(),
                }],
                _ => inner(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn el(tag: &str, children: Vec<HtmlNode>) -> HtmlNode {
        HtmlNode::Element {
            tag: tag.into(),
            attrs: vec![],
            children,
        }
    }

    fn t(s: &str) -> HtmlNode {
        HtmlNode::Text(s.into())
    }

    #[test]
    fn converts_blocks_and_inlines() {
        let nodes = vec![
            el("p", vec![t("a  "), el("b", vec![t("b")]), el("br", vec![])]),
            t("tail"),
            el("ul", vec![el("li", vec![t("x")])]),
            el(
                "details",
                vec![el("summary", vec![t("S")]), el("p", vec![t("D")])],
            ),
        ];
        assert_eq!(
            to_blocks(&nodes),
            vec![
                Block::Paragraph(vec![
                    Inline::Text("a ".into()),
                    Inline::Strong(vec![Inline::Text("b".into())]),
                    Inline::HardBreak
                ]),
                Block::Paragraph(vec![Inline::Text("tail".into())]),
                Block::List {
                    ordered: false,
                    start: 1,
                    tight: true,
                    items: vec![ListItem {
                        task: None,
                        blocks: vec![Block::Paragraph(vec![Inline::Text("x".into())])]
                    }]
                },
                Block::Paragraph(vec![Inline::Text("S".into())]),
                Block::Paragraph(vec![Inline::Text("D".into())]),
            ]
        );
    }

    #[test]
    fn converts_tables() {
        let nodes = vec![el(
            "table",
            vec![
                el("tr", vec![el("th", vec![t("H")])]),
                el("tr", vec![el("td", vec![t("1")])]),
            ],
        )];
        assert_eq!(
            to_blocks(&nodes),
            vec![Block::Table {
                aligns: vec![Align::None],
                header: vec![vec![Inline::Text("H".into())]],
                rows: vec![vec![vec![Inline::Text("1".into())]]],
            }]
        );
    }
}
