//! Pandoc native generation (`docs/design/export.md#export-flow`).
//!
//! The export model is written as Pandoc's `native` format (the Haskell
//! `show` form of the Pandoc AST). Strings are emitted as pure ASCII with
//! numeric escapes so the encoding of the pipe never matters. The table
//! constructor changed in Pandoc 2.10 and `Underline` was added in 2.10, so
//! generation takes the detected Pandoc version.

use std::fmt::Write as _;

use sumi_syntax::Align;

use crate::ir::{Block, Inline, IrDocument, ListItem};
use crate::pandoc::PandocVersion;

/// Haskell string literal.
fn hs(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    let mut pending_numeric = false;
    for c in s.chars() {
        if pending_numeric && c.is_ascii_digit() {
            o.push_str("\\&");
        }
        pending_numeric = false;
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            ' '..='~' => o.push(c),
            _ => {
                let _ = write!(o, "\\{}", c as u32);
                pending_numeric = true;
            }
        }
    }
    o.push('"');
    o
}

fn attr(id: &str, classes: &[&str]) -> String {
    let cls: Vec<String> = classes.iter().map(|c| hs(c)).collect();
    format!("({},[{}],[])", hs(id), cls.join(","))
}

struct Native {
    version: PandocVersion,
    footnotes: Vec<Vec<Block>>,
}

/// Writes `doc` as a standalone Pandoc native document.
pub(crate) fn write(doc: &IrDocument, author: Option<&str>, version: &PandocVersion) -> String {
    let mut footnotes = vec![Vec::new(); doc.footnotes.len() + 1];
    for f in &doc.footnotes {
        if let Some(slot) = footnotes.get_mut(f.number) {
            slot.clone_from(&f.blocks);
        }
    }
    let n = Native {
        version: version.clone(),
        footnotes,
    };
    let mut meta = vec![format!(
        "({},MetaInlines {})",
        hs("title"),
        n.inlines(&[Inline::Text(doc.title.clone())])
    )];
    if let Some(a) = author {
        meta.push(format!(
            "({},MetaInlines {})",
            hs("author"),
            n.inlines(&[Inline::Text(a.to_owned())])
        ));
    }
    meta.sort();
    format!(
        "Pandoc (Meta {{unMeta = fromList [{}]}}) {}\n",
        meta.join(","),
        n.blocks(&doc.blocks)
    )
}

fn align(a: Align) -> &'static str {
    match a {
        Align::None => "AlignDefault",
        Align::Left => "AlignLeft",
        Align::Center => "AlignCenter",
        Align::Right => "AlignRight",
    }
}

impl Native {
    fn modern_tables(&self) -> bool {
        self.version >= PandocVersion::new(&[2, 10])
    }

    fn blocks(&self, bs: &[Block]) -> String {
        let v: Vec<String> = bs.iter().filter_map(|b| self.block(b, false)).collect();
        format!("[{}]", v.join(","))
    }

    fn item(&self, item: &ListItem, tight: bool) -> String {
        let mut v: Vec<String> = Vec::new();
        for (i, b) in item.blocks.iter().enumerate() {
            let mut b = b.clone();
            if i == 0
                && let Some(checked) = item.task
            {
                let mark = if checked { "\u{2612}" } else { "\u{2610}" };
                b = match b {
                    Block::Paragraph(mut c) => {
                        c.insert(0, Inline::Text(format!("{mark} ")));
                        Block::Paragraph(c)
                    }
                    other => {
                        if let Some(s) =
                            self.block(&Block::Paragraph(vec![Inline::Text(mark.into())]), tight)
                        {
                            v.push(s);
                        }
                        other
                    }
                };
            }
            if let Some(s) = self.block(&b, tight) {
                v.push(s);
            }
        }
        if item.blocks.is_empty()
            && let Some(checked) = item.task
        {
            let mark = if checked { "\u{2612}" } else { "\u{2610}" };
            v.push(format!(
                "Plain {}",
                self.inlines(&[Inline::Text(mark.into())])
            ));
        }
        format!("[{}]", v.join(","))
    }

    fn block(&self, b: &Block, tight: bool) -> Option<String> {
        Some(match b {
            Block::Heading {
                level,
                anchor,
                content,
            } => format!(
                "Header {level} {} {}",
                attr(anchor, &[]),
                self.inlines(content)
            ),
            Block::Paragraph(c) => {
                if tight {
                    format!("Plain {}", self.inlines(c))
                } else {
                    format!("Para {}", self.inlines(c))
                }
            }
            Block::Quote(c) => format!("BlockQuote {}", self.blocks(c)),
            Block::Callout { kind, content } => {
                let class = kind.word().to_ascii_lowercase();
                format!("Div {} {}", attr("", &[&class]), self.blocks(content))
            }
            Block::List {
                ordered,
                start,
                tight,
                items,
            } => {
                let items: Vec<String> = items.iter().map(|i| self.item(i, *tight)).collect();
                if *ordered {
                    format!("OrderedList ({start},Decimal,Period) [{}]", items.join(","))
                } else {
                    format!("BulletList [{}]", items.join(","))
                }
            }
            Block::Code { lang, text, .. } => {
                let classes: Vec<&str> = if lang.is_empty() { vec![] } else { vec![lang] };
                format!("CodeBlock {} {}", attr("", &classes), hs(text))
            }
            Block::Math { tex, .. } => format!("Para [Math DisplayMath {}]", hs(tex)),
            Block::Diagram { lang, source, .. } => {
                format!("CodeBlock {} {}", attr("", &[lang]), hs(source))
            }
            Block::Table {
                aligns,
                header,
                rows,
            } => self.table(aligns, header, rows),
            Block::Html { source, .. } => {
                format!("RawBlock (Format \"html\") {}", hs(source))
            }
            Block::Rule => "HorizontalRule".into(),
            Block::Toc => return None,
        })
    }

    fn cell_blocks(&self, c: &[Inline]) -> String {
        if c.is_empty() {
            "[]".into()
        } else {
            format!("[Plain {}]", self.inlines(c))
        }
    }

    fn table(&self, aligns: &[Align], header: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>]) -> String {
        let cols = aligns
            .len()
            .max(header.len())
            .max(rows.iter().map(Vec::len).max().unwrap_or(0));
        let al = |i: usize| align(aligns.get(i).copied().unwrap_or_default());
        let empty: Vec<Inline> = Vec::new();
        let get = |r: &[Vec<Inline>], i: usize| r.get(i).map_or(empty.clone(), Clone::clone);
        if self.modern_tables() {
            let specs: Vec<String> = (0..cols)
                .map(|i| format!("({},ColWidthDefault)", al(i)))
                .collect();
            let row = |r: &[Vec<Inline>]| {
                let cells: Vec<String> = (0..cols)
                    .map(|i| {
                        format!(
                            "Cell (\"\",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) {}",
                            self.cell_blocks(&get(r, i))
                        )
                    })
                    .collect();
                format!("Row (\"\",[],[]) [{}]", cells.join(","))
            };
            let body: Vec<String> = rows.iter().map(|r| row(r)).collect();
            format!(
                "Table (\"\",[],[]) (Caption Nothing []) [{}] (TableHead (\"\",[],[]) [{}]) [TableBody (\"\",[],[]) (RowHeadColumns 0) [] [{}]] (TableFoot (\"\",[],[]) [])",
                specs.join(","),
                row(header),
                body.join(",")
            )
        } else {
            let als: Vec<&str> = (0..cols).map(al).collect();
            let widths = vec!["0.0"; cols].join(",");
            let row = |r: &[Vec<Inline>]| {
                let cells: Vec<String> = (0..cols).map(|i| self.cell_blocks(&get(r, i))).collect();
                format!("[{}]", cells.join(","))
            };
            let body: Vec<String> = rows.iter().map(|r| row(r)).collect();
            format!(
                "Table [] [{}] [{widths}] {} [{}]",
                als.join(","),
                row(header),
                body.join(",")
            )
        }
    }

    fn inlines(&self, c: &[Inline]) -> String {
        let mut v = Vec::new();
        for i in c {
            self.inline(i, &mut v);
        }
        format!("[{}]", v.join(","))
    }

    fn inline(&self, i: &Inline, v: &mut Vec<String>) {
        let wrap = |name: &str, c: &[Inline]| format!("{name} {}", self.inlines(c));
        match i {
            Inline::Text(s) => {
                let mut word = String::new();
                for ch in s.chars() {
                    if ch == ' ' || ch == '\t' || ch == '\n' {
                        if !word.is_empty() {
                            v.push(format!("Str {}", hs(&word)));
                            word.clear();
                        }
                        if v.last().is_none_or(|l| l != "Space") {
                            v.push("Space".into());
                        }
                    } else {
                        word.push(ch);
                    }
                }
                if !word.is_empty() {
                    v.push(format!("Str {}", hs(&word)));
                }
            }
            Inline::Code(s) => v.push(format!("Code (\"\",[],[]) {}", hs(s))),
            Inline::SoftBreak => v.push("SoftBreak".into()),
            Inline::HardBreak => v.push("LineBreak".into()),
            Inline::Emph(c) => v.push(wrap("Emph", c)),
            Inline::Strong(c) => v.push(wrap("Strong", c)),
            Inline::Strike(c) => v.push(wrap("Strikeout", c)),
            Inline::Sub(c) => v.push(wrap("Subscript", c)),
            Inline::Sup(c) => v.push(wrap("Superscript", c)),
            Inline::Highlight(c) => {
                v.push(format!("Span {} {}", attr("", &["mark"]), self.inlines(c)))
            }
            Inline::Underline(c) => {
                if self.version >= PandocVersion::new(&[2, 10]) {
                    v.push(wrap("Underline", c));
                } else {
                    v.push(format!(
                        "Span {} {}",
                        attr("", &["underline"]),
                        self.inlines(c)
                    ));
                }
            }
            Inline::Link {
                dest,
                title,
                content,
            } => v.push(format!(
                "Link (\"\",[],[]) {} ({},{})",
                self.inlines(content),
                hs(dest),
                hs(title)
            )),
            Inline::Image { dest, title, alt } => v.push(format!(
                "Image (\"\",[],[]) {} ({},{})",
                self.inlines(&[Inline::Text(alt.clone())]),
                hs(dest),
                hs(title)
            )),
            Inline::Math { tex, .. } => v.push(format!("Math InlineMath {}", hs(tex))),
            Inline::FootnoteRef { number } => {
                let blocks = self.footnotes.get(*number).cloned().unwrap_or_default();
                v.push(format!("Note {}", self.blocks(&blocks)));
            }
            Inline::Html(raw) => v.push(format!("RawInline (Format \"html\") {}", hs(raw))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::tests::ir;
    use pretty_assertions::assert_eq;

    fn v3() -> PandocVersion {
        PandocVersion::new(&[3, 1])
    }

    #[test]
    fn escapes_to_ascii() {
        assert_eq!(hs("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(hs("墨1"), "\"\\22696\\&1\"");
        assert_eq!(hs("é x"), "\"\\233 x\"");
        assert_eq!(hs("\n"), "\"\\10\"");
    }

    #[test]
    fn writes_document_structure() {
        let d = ir("# A b\n\n**B** `c` [l](u \"t\")\n");
        let out = write(&d, Some("Ann"), &v3());
        assert_eq!(
            out,
            "Pandoc (Meta {unMeta = fromList [(\"author\",MetaInlines [Str \"Ann\"]),(\"title\",MetaInlines [Str \"Untitled\"])]}) \
             [Header 1 (\"a-b\",[],[]) [Str \"A\",Space,Str \"b\"],\
             Para [Strong [Str \"B\"],Space,Code (\"\",[],[]) \"c\",Space,Link (\"\",[],[]) [Str \"l\"] (\"u\",\"t\")]]\n"
        );
    }

    #[test]
    fn lists_tasks_footnotes_math() {
        let d = ir("- [x] a\n- b\n\n3. c\n\nx[^n] $y$\n\n[^n]: note\n");
        let out = write(&d, None, &v3());
        assert!(
            out.contains(
                "BulletList [[Plain [Str \"\\9746\",Space,Str \"a\"]],[Plain [Str \"b\"]]]"
            ),
            "{out}"
        );
        assert!(
            out.contains("OrderedList (3,Decimal,Period) [[Plain [Str \"c\"]]]"),
            "{out}"
        );
        assert!(out.contains("Note [Para [Str \"note\"]]"), "{out}");
        assert!(out.contains("Math InlineMath \"y\""), "{out}");
    }

    #[test]
    fn table_syntax_depends_on_version() {
        let d = ir("| a | b |\n|:-|-|\n| 1 | 2 |\n");
        let new = write(&d, None, &v3());
        assert!(new.contains("Table (\"\",[],[]) (Caption Nothing []) [(AlignLeft,ColWidthDefault),(AlignDefault,ColWidthDefault)] (TableHead"), "{new}");
        assert!(new.contains(
            "Cell (\"\",[],[]) AlignDefault (RowSpan 1) (ColSpan 1) [Plain [Str \"1\"]]"
        ));
        let old = write(&d, None, &PandocVersion::new(&[2, 9, 2]));
        assert!(old.contains("Table [] [AlignLeft,AlignDefault] [0.0,0.0] [[Plain [Str \"a\"]],[Plain [Str \"b\"]]] [[[Plain [Str \"1\"]],[Plain [Str \"2\"]]]]"), "{old}");
    }
}
