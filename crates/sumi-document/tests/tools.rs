//! Links, comments, inline math, code tools and visible text.

#![allow(clippy::unwrap_used)]
use pretty_assertions::assert_eq;
use sumi_document::{
    Command, Document, DocumentId, EditSettings, InlineFormat, Outcome, Selection, caret_context,
    code_source_at, execute, plain_text,
};
use sumi_text::FileFormat;

fn doc(text: &str, anchor: usize, focus: usize) -> Document {
    let mut d = Document::new(
        DocumentId(1),
        text,
        FileFormat::default(),
        EditSettings::default(),
    );
    d.set_selection(Selection::range(anchor, focus));
    d
}

/// Runs `cmd`; checks text, selection and that one undo restores the text.
fn check(text: &str, s: (usize, usize), cmd: &Command, expect: &str, sel: (usize, usize)) {
    let mut d = doc(text, s.0, s.1);
    execute(&mut d, cmd, 0);
    assert_eq!(d.text(), expect);
    assert_eq!((d.selection().anchor, d.selection().focus), sel, "{expect}");
    d.tree().check_invariants().unwrap();
    if text != expect {
        d.undo();
        assert_eq!(d.text(), text, "one undo step");
    }
}

#[test]
fn link_wraps_the_selection_and_edits_existing_targets() {
    let c = Command::Link;
    check("see docs", (4, 8), &c, "see [docs]()", (11, 11));
    check("", (0, 0), &c, "[]()", (1, 1));
    check("a", (1, 1), &c, "a[]()", (2, 2));
    check("a ] b", (0, 5), &c, "[a \\] b]()", (9, 9));
    // Inside a link the target is selected, the text is unchanged.
    let l = "x [ab](u/v(1) \"t\") y";
    check(l, (4, 4), &c, l, (7, 13));
    let l = "[ab](<a b>)";
    check(l, (2, 2), &c, l, (6, 9));
    let l = "[ab][r]\n\n[r]: http://e.com \"T\"";
    check(l, (2, 2), &c, l, (14, 26));
    let l = "<http://e.com>";
    check(l, (4, 4), &c, l, (1, 13));
    // Not in code, across blocks or around another link.
    check("```\nab\n```", (4, 6), &c, "```\nab\n```", (4, 6));
    check("a\n\nb", (0, 4), &c, "a\n\nb", (0, 4));
    check("a `bc` d", (4, 4), &c, "a `bc` d", (4, 4));
    check("a [b](c) d", (0, 10), &c, "a [b](c) d", (0, 10));
}

#[test]
fn image_uses_the_selection_as_alternative_text() {
    let c = Command::Image;
    check("cat", (0, 3), &c, "![cat]()", (7, 7));
    check("", (0, 0), &c, "![]()", (4, 4));
    check("![cat](a.png)", (3, 3), &c, "![cat](a.png)", (7, 12));
}

#[test]
fn comment_toggles_inline_and_at_the_start_of_a_line() {
    let c = Command::ToggleFormat(InlineFormat::Comment);
    check("a bc d", (2, 4), &c, "a <!-- bc --> d", (7, 9));
    check("a <!-- bc --> d", (7, 9), &c, "a bc d", (2, 4));
    check("bc", (0, 2), &c, "<!-- bc -->", (5, 7));
    check("<!-- bc -->", (5, 7), &c, "bc", (0, 2));
    check("<!-- bc -->", (6, 6), &c, "bc", (1, 1));
    check("a --> b", (0, 7), &c, "a --> b", (0, 7));
}

#[test]
fn inline_math_uses_the_enabled_delimiters() {
    let c = Command::ToggleFormat(InlineFormat::Math);
    check("a x d", (2, 3), &c, "a \\(x\\) d", (4, 5));
    check("a \\(x\\) d", (4, 5), &c, "a x d", (2, 3));
    let mut d = doc("a x d", 1, 4);
    let mut s = d.settings().clone();
    s.parse.inline_math = true;
    d.set_settings(s);
    execute(&mut d, &c, 0);
    assert_eq!(d.text(), "a $x$ d");
    execute(&mut d, &c, 0);
    assert_eq!(d.text(), "a x d");
}

#[test]
fn read_only_documents_reject_the_new_commands() {
    for cmd in [
        Command::Link,
        Command::Image,
        Command::ToggleFormat(InlineFormat::Comment),
        Command::IndentCode(vec![(0, "  ".into())]),
    ] {
        let mut d = doc("abc", 0, 3);
        d.set_read_only(true);
        assert_eq!(execute(&mut d, &cmd, 0), Outcome::ReadOnly);
        assert_eq!(d.text(), "abc");
    }
}

#[test]
fn code_source_and_indentation_skip_container_prefixes() {
    let text = "> ```rust\n> a\n>   b\n> ```";
    let mut d = doc(text, 12, 12);
    let code = code_source_at(&d).unwrap();
    assert_eq!((code.info.as_str(), code.text.as_str()), ("rust", "a\n  b"));
    assert_eq!(code.selected, 0..1);
    execute(
        &mut d,
        &Command::IndentCode(vec![(0, "    ".into()), (1, String::new())]),
        0,
    );
    assert_eq!(d.text(), "> ```rust\n>     a\n> b\n> ```");
    assert_eq!(d.undo().len(), 1);
    assert_eq!(d.text(), text);
    assert!(code_source_at(&doc("plain", 0, 0)).is_none());
}

#[test]
fn selected_code_lines() {
    let text = "```\na\nb\nc\n```";
    let lines = |a, b| code_source_at(&doc(text, a, b)).unwrap().selected;
    assert_eq!(lines(4, 4), 0..1);
    assert_eq!(lines(4, 6), 0..1, "ends at the start of the next line");
    assert_eq!(lines(5, 7), 0..2);
    assert_eq!(lines(4, 9), 0..3);
}

#[test]
fn plain_text_drops_markup() {
    let text = "# T *i*\n\n[l](u) `c` :smile:\n\n- a\n- b\n\n| x | y |\n| - | - |\n| 1 |  |\n\n```\nq\n```";
    let d = doc(text, 0, 0);
    assert_eq!(
        plain_text(&d, &(0..d.len())),
        "T i\n\nl c 😄\n\na\nb\n\nx\ty\n1\t\n\nq"
    );
    let d = doc("ab **cd** ef", 0, 0);
    assert_eq!(plain_text(&d, &(1..6)), "b c");
}

#[test]
fn caret_context_names_what_is_there() {
    let ctx = |t: &str, p| caret_context(&doc(t, p, p));
    assert!(ctx("| a |\n| - |", 2).table);
    assert!(ctx("```\na\n```", 4).code);
    assert_eq!(ctx("[a](b)", 2).link.as_deref(), Some("b"));
    assert_eq!(ctx("![a](b)", 0).image.as_deref(), Some("b"));
    assert_eq!(ctx(":smile:", 0).emoji, Some("😄"));
    assert_eq!(ctx("plain", 2), Default::default());
}
