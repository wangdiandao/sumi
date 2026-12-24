//! Parser and tree tests. Test names carry acceptance IDs (D04, D05, …).

use super::*;
use pretty_assertions::assert_eq;
use sumi_text::ScalarIndex;

fn opts() -> ParseOptions {
    ParseOptions::default()
}

fn parse(text: &str) -> SyntaxTree {
    let mut ids = IdAllocator::new();
    SyntaxTree::parse(text, &opts(), &mut ids, 1)
}

fn slice(text: &str, r: &std::ops::Range<usize>) -> String {
    text.chars().skip(r.start).take(r.len()).collect()
}

/// Compact structural dump: `kind[content lines]` with children in braces.
fn dump(text: &str, tree: &SyntaxTree) -> String {
    fn walk(text: &str, tree: &SyntaxTree, idx: usize, out: &mut Vec<String>) {
        let b = tree.block(idx);
        let mut s = b.kind.name().to_owned();
        match &b.kind {
            BlockKind::Heading { level, .. } => s.push_str(&level.to_string()),
            BlockKind::List { ordered, tight, .. } => {
                s.push_str(if *ordered { "(ol" } else { "(ul" });
                s.push_str(if *tight { ",tight)" } else { ",loose)" });
            }
            BlockKind::ListItem { task: Some(c) } => s.push_str(if *c { "[x]" } else { "[ ]" }),
            BlockKind::Callout(k) => s.push_str(&format!("({})", k.word())),
            _ => {}
        }
        if !b.lines.is_empty() {
            let lines: Vec<String> = b.lines.iter().map(|l| slice(text, l)).collect();
            s.push_str(&format!("{:?}", lines.join("\n")));
        }
        if !b.children.is_empty() {
            let mut inner = Vec::new();
            for &c in &b.children {
                walk(text, tree, c, &mut inner);
            }
            s.push_str(&format!("{{{}}}", inner.join(" ")));
        }
        out.push(s);
    }
    let mut out = Vec::new();
    for &r in tree.roots() {
        walk(text, tree, r, &mut out);
    }
    out.join(" ")
}

fn d(text: &str) -> String {
    let tree = parse(text);
    tree.check_invariants().unwrap();
    dump(text, &tree)
}

#[test]
fn d04_basic_blocks() {
    assert_eq!(d("# ab"), r#"heading1"ab""#);
    assert_eq!(d("## ab ##"), r#"heading2"ab""#);
    assert_eq!(d("#ab"), r##"paragraph"#ab""##);
    assert_eq!(d("a\nb\n\nc"), r#"paragraph"a\nb" paragraph"c""#);
    assert_eq!(d("> ab\n> cd"), r#"blockquote{paragraph"ab\ncd"}"#);
    assert_eq!(d("> ab\ncd"), r#"blockquote{paragraph"ab\ncd"}"#);
    assert_eq!(
        d("- a\n- b"),
        r#"list(ul,tight){list_item{paragraph"a"} list_item{paragraph"b"}}"#
    );
    assert_eq!(
        d("- a\n\n- b"),
        r#"list(ul,loose){list_item{paragraph"a"} list_item{paragraph"b"}}"#
    );
    assert_eq!(
        d("1. a\n2. b"),
        r#"list(ol,tight){list_item{paragraph"a"} list_item{paragraph"b"}}"#
    );
    assert_eq!(
        d("- [ ] a\n- [x] b"),
        r#"list(ul,tight){list_item[ ]{paragraph"a"} list_item[x]{paragraph"b"}}"#
    );
    assert_eq!(d("- [ ] "), r#"list(ul,tight){list_item[ ]}"#);
    assert_eq!(d("- "), r#"list(ul,tight){list_item}"#);
    assert_eq!(d("***"), "thematic_break");
    assert_eq!(d("a\n---"), r#"heading2"a""#);
    assert_eq!(d("a\n==="), r#"heading1"a""#);
    assert_eq!(
        d("- a\n  - b"),
        r#"list(ul,tight){list_item{paragraph"a" list(ul,tight){list_item{paragraph"b"}}}}"#
    );
}

#[test]
fn blocks_nest_when_opened_on_the_same_line() {
    assert_eq!(d("> # a"), r#"blockquote{heading1"a"}"#);
    assert_eq!(d("> ```\n> a\n> ```"), r#"blockquote{code_fence"a"}"#);
    assert_eq!(
        d("- ```\n  a\n  ```\n- b"),
        r#"list(ul,tight){list_item{code_fence"a"} list_item{paragraph"b"}}"#
    );
    assert_eq!(
        d("> - a\n> - b"),
        r#"blockquote{list(ul,tight){list_item{paragraph"a"} list_item{paragraph"b"}}}"#
    );
    assert_eq!(d("> > a"), r#"blockquote{blockquote{paragraph"a"}}"#);
}

#[test]
fn d04_code_math_html_toc() {
    assert_eq!(d("```js\nlet a;\n```"), r#"code_fence"let a;""#);
    assert_eq!(
        d("    code\n\npara"),
        r#"indented_code"code" paragraph"para""#
    );
    assert_eq!(d("$$\nx^2\n$$"), r#"math_block"x^2""#);
    assert_eq!(d("\\[\nx\n\\]"), r#"math_block"x""#);
    assert_eq!(
        d("<div>\nhi\n</div>\n\np"),
        r#"html_block"<div>\nhi\n</div>" paragraph"p""#
    );
    assert_eq!(d("[toc]"), "toc");
    assert_eq!(d("[TOC]\n\na"), r#"toc paragraph"a""#);
    assert_eq!(
        d("---\ntitle: x\n---\nbody"),
        r#"front_matter"title: x" paragraph"body""#
    );
    assert_eq!(
        d("[a]: /url \"t\"\n\n[a]"),
        r#"link_ref_def"[a]: /url \"t\"" paragraph"[a]""#
    );
    assert_eq!(
        d("[^1]: note\n\ntext[^1]"),
        r#"footnote_def{paragraph"note"} paragraph"text[^1]""#
    );
}

#[test]
fn d04_tables() {
    let text = "| A | B |\n| --- | :-: |\n| x | y |\n\nz";
    assert_eq!(
        d(text),
        r#"table{table_row{table_cell"A" table_cell"B"} table_row{table_cell"x" table_cell"y"}} paragraph"z""#
    );
    let tree = parse(text);
    let table = tree.block(tree.roots()[0]);
    assert_eq!(
        table.kind,
        BlockKind::Table {
            aligns: vec![Align::None, Align::Center]
        }
    );
    // Empty cells: caret position after one padding space.
    let text = "| A | B |\n| --- | --- |\n|  |  |";
    let tree = parse(text);
    let row = tree.block(tree.roots()[0]).children[1];
    let cell = tree.block(tree.block(row).children[0]);
    assert_eq!(cell.lines, vec![26..26]);
    // Code spans keep their pipes.
    assert_eq!(
        d("a | b\n--|--\n`x|y` | z"),
        r#"table{table_row{table_cell"a" table_cell"b"} table_row{table_cell"`x|y`" table_cell"z"}}"#
    );
}

#[test]
fn d05_unclosed_constructs_keep_text() {
    // Unclosed math stays a paragraph and does not swallow following blocks.
    assert_eq!(d("$$\nx\n\n# h"), r#"paragraph"$$\nx" heading1"h""#);
    // Unclosed front matter is a thematic break followed by content.
    assert_eq!(d("---\na: b"), r#"thematic_break paragraph"a: b""#);
    // Unclosed fence keeps all text as code (CommonMark), nothing is lost.
    let tree = parse("```\na\n\nb");
    let b = tree.block(tree.roots()[0]);
    assert_eq!(
        b.kind,
        BlockKind::CodeFence {
            fence: '`',
            fence_len: 3,
            closed: false
        }
    );
    assert_eq!(b.lines.len(), 3);
}

#[test]
fn d10_disabled_extensions_stay_text() {
    let mut o = opts();
    o.toc = false;
    o.callouts = false;
    let mut ids = IdAllocator::new();
    let text = "[toc]\n\n> [!NOTE]\n> x";
    let tree = SyntaxTree::parse(text, &o, &mut ids, 1);
    assert_eq!(
        dump(text, &tree),
        r#"paragraph"[toc]" blockquote{paragraph"[!NOTE]\nx"}"#
    );
    o.callouts = true;
    let tree = SyntaxTree::parse(text, &o, &mut ids, 1);
    assert_eq!(
        dump(text, &tree),
        r#"paragraph"[toc]" callout(NOTE){paragraph"x"}"#
    );
    // Unknown alert type stays a quote.
    let text = "> [!FOO]\n> x";
    let tree = SyntaxTree::parse(text, &o, &mut ids, 1);
    assert_eq!(dump(text, &tree), r#"blockquote{paragraph"[!FOO]\nx"}"#);
}

#[test]
fn ranges_and_markers() {
    let text = "# ab\n\n- [x] cd\n\n> ef";
    let tree = parse(text);
    let h = tree.block(tree.roots()[0]);
    assert_eq!(h.range, 0..4);
    assert_eq!(h.marker, 0..2);
    assert_eq!(h.lines, vec![2..4]);
    let item = tree.block(tree.block(tree.roots()[1]).children[0]);
    assert_eq!(item.marker, 6..8);
    assert_eq!(item.aux, 8..11);
    assert_eq!(tree.block(item.children[0]).lines, vec![12..14]);
    let quote = tree.block(tree.roots()[2]);
    assert_eq!(quote.marker, 16..18);
    assert_eq!(tree.block(quote.children[0]).lines, vec![18..20]);
}

fn inlines(text: &str, o: &ParseOptions) -> String {
    let mut ids = IdAllocator::new();
    let tree = SyntaxTree::parse(text, o, &mut ids, 1);
    let index = ScalarIndex::new(text);
    let mut out = Vec::new();
    fn walk(text: &str, toks: &[InlineToken], out: &mut Vec<String>) {
        for t in toks {
            let name = match &t.kind {
                InlineKind::Text => "t",
                InlineKind::Escape => "esc",
                InlineKind::Entity { .. } => "ent",
                InlineKind::SoftBreak => "sb",
                InlineKind::HardBreak => "hb",
                InlineKind::Emphasis => "em",
                InlineKind::Strong => "strong",
                InlineKind::Strikethrough => "del",
                InlineKind::Highlight => "mark",
                InlineKind::Subscript => "sub",
                InlineKind::Superscript => "sup",
                InlineKind::Underline => "u",
                InlineKind::Code => "code",
                InlineKind::InlineMath { .. } => "math",
                InlineKind::Link { .. } => "link",
                InlineKind::Image { .. } => "img",
                InlineKind::Autolink { .. } => "url",
                InlineKind::Emoji { .. } => "emoji",
                InlineKind::FootnoteRef { .. } => "fn",
                InlineKind::InlineHtml => "html",
                InlineKind::HtmlComment => "comment",
            };
            if t.children.is_empty() {
                out.push(format!("{name}({:?})", slice(text, &t.content)));
            } else {
                let mut inner = Vec::new();
                walk(text, &t.children, &mut inner);
                out.push(format!("{name}[{}]", inner.join(",")));
            }
        }
    }
    for (i, b) in tree.blocks().iter().enumerate() {
        if b.kind.has_inline_content() {
            let toks = block_inlines(&tree, i, text, &index, o);
            walk(text, &toks, &mut out);
        }
    }
    out.join(" ")
}

#[test]
fn d06_inline_tokens() {
    let o = opts();
    assert_eq!(
        inlines("a **b** *c*", &o),
        r#"t("a ") strong[t("b")] t(" ") em[t("c")]"#
    );
    assert_eq!(inlines("***a***", &o), r#"em[strong[t("a")]]"#);
    assert_eq!(inlines(r"\*a\*", &o), r#"esc("*") t("a") esc("*")"#);
    assert_eq!(inlines("`a*b*`", &o), r#"code("a*b*")"#);
    assert_eq!(inlines("`` a`b ``", &o), r#"code("a`b")"#);
    assert_eq!(inlines("[x](http://a)", &o), r#"link[t("x")]"#);
    assert_eq!(inlines("![alt](p.png){width=50%}", &o), r#"img[t("alt")]"#);
    assert_eq!(
        inlines("~~d~~ <u>u</u>", &o),
        r#"del[t("d")] t(" ") u[t("u")]"#
    );
    assert_eq!(
        inlines("a :smile: b", &o),
        r#"t("a ") emoji("smile") t(" b")"#
    );
    assert_eq!(
        inlines("see www.example.com.", &o),
        r#"t("see ") url("www.example.com") t(".")"#
    );
    assert_eq!(
        inlines("x <!-- c --> y", &o),
        r#"t("x ") comment("<!-- c -->") t(" y")"#
    );
    assert_eq!(inlines("a  \nb", &o), r#"t("a") hb("") t("b")"#);
    assert_eq!(inlines("&amp;", &o), r#"ent("&amp;")"#);
    assert_eq!(inlines("# 1. x", &o), r#"t("1. x")"#);
    assert_eq!(inlines("[^1]\n\n[^1]: n", &o), r#"fn("1") t("n")"#);
}

#[test]
fn b05_reference_links_resolve_and_undefined_stay_text() {
    let o = opts();
    assert_eq!(inlines("[a]\n\n[A]: /x", &o), r#"link[t("a")]"#);
    assert_eq!(inlines("[nope]", &o), r#"t("[nope]")"#);
}

#[test]
fn inline_math_rules() {
    let mut o = opts();
    o.inline_math = true;
    assert_eq!(inlines("$x^2+1$", &o), r#"math("x^2+1")"#);
    assert_eq!(inlines("$5 and $6", &o), r#"t("$5 and $6")"#);
    assert_eq!(inlines("$ x$", &o), r#"t("$ x$")"#);
    assert_eq!(inlines("$x $", &o), r#"t("$x $")"#);
    assert_eq!(inlines("$x$2", &o), r#"t("$x$2")"#);
    assert_eq!(inlines("a $$x$$ b", &o), r#"t("a ") math("x") t(" b")"#);
    // Off by default: dollars are text, LaTeX delimiters are on.
    let o = opts();
    assert_eq!(inlines("$x$", &o), r#"t("$x$")"#);
    assert_eq!(
        inlines(r"a \(x+y\) b", &o),
        r#"t("a ") math("x+y") t(" b")"#
    );
}

#[test]
fn optional_extensions() {
    let mut o = opts();
    assert_eq!(inlines("==a==", &o), r#"t("==a==")"#);
    o.highlight = true;
    o.superscript = true;
    o.subscript = true;
    assert_eq!(
        inlines("==a== x^2^ H~2~O", &o),
        r#"mark[t("a")] t(" x") sup[t("2")] t(" H") sub[t("2")] t("O")"#
    );
}

fn reparse_check(
    old: &str,
    start: usize,
    end: usize,
    insert: &str,
) -> (SyntaxTree, SyntaxTree, TreeDiff, String) {
    let mut ids = IdAllocator::new();
    let o = opts();
    let tree = SyntaxTree::parse(old, &o, &mut ids, 1);
    let mut chars: Vec<char> = old.chars().collect();
    chars.splice(start..end, insert.chars());
    let new: String = chars.into_iter().collect();
    let change = TextChange {
        start,
        old_end: end,
        new_end: start + insert.chars().count(),
    };
    let (inc, diff) = tree.reparse(&new, change, &o, &mut ids, 2);
    inc.check_invariants().unwrap();
    let full = SyntaxTree::parse(&new, &o, &mut IdAllocator::new(), 2);
    assert_eq!(
        dump(&new, &inc),
        dump(&new, &full),
        "incremental != full for {new:?}"
    );
    // Structure identical apart from IDs/revisions.
    let strip = |t: &SyntaxTree| {
        t.blocks()
            .iter()
            .map(|b| {
                (
                    b.kind.clone(),
                    b.range.clone(),
                    b.lines.clone(),
                    b.marker.clone(),
                    b.children.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(strip(&inc), strip(&full));
    (tree, inc, diff, new)
}

#[test]
fn d09_incremental_reparse_matches_full_parse() {
    let doc = "# Title\n\npara one\nline two\n\n- a\n- b\n\n> quote\n\n```\ncode\n```\n\ntail";
    let n = doc.chars().count();
    // Insert/delete at every position.
    for pos in 0..=n {
        reparse_check(doc, pos, pos, "x");
        reparse_check(doc, pos, pos, "\n");
        reparse_check(doc, pos, pos, "# ");
        reparse_check(doc, pos, pos, "```\n");
        if pos < n {
            reparse_check(doc, pos, pos + 1, "");
        }
    }
}

#[test]
fn d09_node_identity_is_stable() {
    let doc = "# Title\n\npara one\n\n- a\n- b\n\ntail";
    // Typing inside "para one" keeps every ID.
    let (old, new, diff, _) = reparse_check(doc, 12, 12, "X");
    let ids = |t: &SyntaxTree| t.blocks().iter().map(|b| b.id).collect::<Vec<_>>();
    assert_eq!(ids(&old), ids(&new));
    assert_eq!(diff.changed.len(), 1);
    assert!(diff.added.is_empty() && diff.removed.is_empty());
    // Unchanged blocks keep their revision.
    let title = new.block(new.roots()[0]);
    assert_eq!(title.revision, 1);
    // Splitting a paragraph: the first part keeps the original ID.
    let para_id = old.block(old.roots()[1]).id;
    let (_, new, diff, text) = reparse_check(doc, 13, 13, "\n\n");
    assert_eq!(new.block(new.roots()[1]).id, para_id);
    assert_eq!(slice(&text, &new.block(new.roots()[1]).range), "para");
    assert_eq!(diff.added.len(), 1);
    // Merging two paragraphs keeps the first ID; the second is retired.
    let doc2 = "a\n\nb\n\nc";
    let (old, new, diff, _) = reparse_check(doc2, 1, 3, "");
    assert_eq!(new.block(new.roots()[0]).id, old.block(old.roots()[0]).id);
    assert_eq!(diff.removed, vec![old.block(old.roots()[1]).id]);
}
