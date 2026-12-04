//! Deterministic input–operation–result vectors V01–V28
//! (`docs/design/acceptance.md#ordinary-input-structure-vectors`,
//! `#table-mode-history-vectors`).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers outside #[test]
use pretty_assertions::assert_eq;
use sumi_document::{
    BlockCommand, Command, Document, DocumentId, EditSettings, InlineFormat, Selection,
    TableCommand, execute,
};
use sumi_text::{FileFormat, LineEnding};

fn doc(text: &str, anchor: usize, focus: usize) -> Document {
    let mut d = Document::new(
        DocumentId(1),
        text,
        FileFormat::new_document(LineEnding::Lf),
        EditSettings::default(),
    );
    d.set_selection(Selection::range(anchor, focus));
    d.clear_history();
    d
}

fn sel(d: &Document) -> (usize, usize) {
    let s = d.selection();
    (s.anchor, s.focus)
}

/// Runs one command, checks the result, then Undo → initial and Redo → result.
fn vector(
    id: &str,
    text: &str,
    s: (usize, usize),
    cmd: Command,
    expect: &str,
    expect_sel: (usize, usize),
) {
    let mut d = doc(text, s.0, s.1);
    execute(&mut d, &cmd, 0);
    assert_eq!(d.text(), expect, "{id}: text");
    assert_eq!(sel(&d), expect_sel, "{id}: selection");
    d.tree().check_invariants().unwrap();
    d.undo();
    assert_eq!(d.text(), text, "{id}: undo text");
    assert_eq!(sel(&d), s, "{id}: undo selection");
    d.redo();
    assert_eq!(d.text(), expect, "{id}: redo text");
    assert_eq!(sel(&d), expect_sel, "{id}: redo selection");
}

fn ty(s: &str) -> Command {
    Command::InsertText(s.to_owned())
}

#[test]
fn v01_enter_splits_paragraph() {
    vector("V01", "ab", (1, 1), Command::Enter, "a\n\nb", (3, 3));
}

#[test]
fn v02_shift_enter_single_newline() {
    vector("V02", "ab", (1, 1), Command::ShiftEnter, "a\nb", (2, 2));
    let d = {
        let mut d = doc("ab", 1, 1);
        execute(&mut d, &Command::ShiftEnter, 0);
        d
    };
    assert_eq!(d.tree().roots().len(), 1, "V02: still one paragraph");
}

#[test]
fn v03_backspace_merges_paragraphs() {
    vector("V03", "a\n\nb", (3, 3), Command::Backspace, "ab", (1, 1));
}

#[test]
fn v04_v05_bold_toggle() {
    vector(
        "V04",
        "ab",
        (0, 2),
        Command::ToggleFormat(InlineFormat::Bold),
        "**ab**",
        (2, 4),
    );
    vector(
        "V05",
        "**ab**",
        (2, 4),
        Command::ToggleFormat(InlineFormat::Bold),
        "ab",
        (0, 2),
    );
}

#[test]
fn v06_type_replaces_selection() {
    vector("V06", "abcd", (1, 3), ty("X"), "aXd", (2, 2));
}

#[test]
fn v07_v08_v09_enter_in_heading() {
    vector("V07", "# ab", (3, 3), Command::Enter, "# a\n\nb", (5, 5));
    vector("V08", "# ab", (2, 2), Command::Enter, "\n\n# ab", (0, 0));
    vector("V09", "# ab", (4, 4), Command::Enter, "# ab\n\n", (6, 6));
}

#[test]
fn v08_empty_paragraph_before_heading_accepts_input() {
    let mut d = doc("# ab", 2, 2);
    execute(&mut d, &Command::Enter, 0);
    execute(&mut d, &ty("x"), 0);
    assert_eq!(d.text(), "x\n\n# ab");
}

#[test]
fn v10_v11_v12_lists() {
    vector("V10", "- ab", (3, 3), Command::Enter, "- a\n- b", (6, 6));
    vector("V11", "- ", (2, 2), Command::Enter, "", (0, 0));
    vector(
        "V12",
        "- [x] ab",
        (8, 8),
        Command::Enter,
        "- [x] ab\n- [ ] ",
        (15, 15),
    );
}

#[test]
fn v13_quote_new_paragraph() {
    vector(
        "V13",
        "> ab",
        (4, 4),
        Command::Enter,
        "> ab\n> \n> ",
        (10, 10),
    );
}

#[test]
fn v14_backspace_heading_start() {
    vector("V14", "## ab", (3, 3), Command::Backspace, "ab", (0, 0));
}

#[test]
fn v15_v16_grapheme_backspace() {
    vector("V15", "A😀é中", (2, 2), Command::Backspace, "Aé中", (1, 1));
    vector(
        "V16",
        "Ae\u{301}中",
        (3, 3),
        Command::Backspace,
        "A中",
        (1, 1),
    );
}

#[test]
fn v17_v18_v19_auto_pairing() {
    vector("V17", "ab", (1, 1), ty("("), "a(b", (2, 2));
    vector("V18", "a ", (1, 1), ty("("), "a() ", (2, 2));
    let mut d = doc("a ", 1, 1);
    execute(&mut d, &ty("("), 0);
    execute(&mut d, &ty(")"), 10);
    assert_eq!(d.text(), "a() ", "V18: typing the closer skips it");
    assert_eq!(sel(&d), (3, 3));
    // V19: Backspace inside the auto pair removes both.
    let mut d = doc("a ", 1, 1);
    execute(&mut d, &ty("("), 0);
    execute(&mut d, &Command::Backspace, 10);
    assert_eq!(d.text(), "a ");
    assert_eq!(sel(&d), (1, 1));
}

#[test]
fn v20_task_checkbox() {
    let mut d = doc("- [ ] A", 7, 7);
    execute(&mut d, &Command::ToggleTask(3), 0);
    assert_eq!(d.text(), "- [x] A");
    assert_eq!(sel(&d), (7, 7));
    d.undo();
    assert_eq!(d.text(), "- [ ] A");
    d.redo();
    assert_eq!(d.text(), "- [x] A");
}

const TABLE: &str = "| A | B |\n| --- | --- |\n| x | y |\n\nz";
const X_END: usize = 27;

#[test]
fn v21_table_last_row_enter_moves_below() {
    assert_eq!(&TABLE[26..27], "x");
    let mut d = doc(TABLE, X_END, X_END);
    execute(&mut d, &Command::Enter, 0);
    assert_eq!(d.text(), TABLE);
    assert_eq!(sel(&d), (35, 35), "caret at the start of z");
    let table = d.tree().block(d.tree().roots()[0]);
    assert_eq!(table.children.len(), 2, "still one data row");
}

#[test]
fn v22_primary_enter_inserts_row() {
    let mut d = doc(TABLE, X_END, X_END);
    execute(&mut d, &Command::PrimaryEnter, 0);
    let expect = "| A | B |\n| --- | --- |\n| x | y |\n|  |  |\n\nz";
    assert_eq!(d.text(), expect);
    assert_eq!(sel(&d), (36, 36), "focus in the new row's first cell");
    d.undo();
    assert_eq!(d.text(), TABLE);
    // Same through the table menu command.
    let mut d = doc(TABLE, X_END, X_END);
    execute(&mut d, &Command::Table(TableCommand::InsertRowBelow), 0);
    assert_eq!(d.text(), expect);
}

#[test]
fn v23_shift_enter_in_cell() {
    let mut d = doc(TABLE, X_END, X_END);
    execute(&mut d, &Command::ShiftEnter, 0);
    execute(&mut d, &ty("q"), 0);
    assert_eq!(d.text(), "| A | B |\n| --- | --- |\n| x<br>q | y |\n\nz");
    let table = d.tree().block(d.tree().roots()[0]);
    assert_eq!(table.children.len(), 2);
}

#[test]
fn v24_tab_navigation() {
    let mut d = doc(TABLE, X_END, X_END);
    execute(&mut d, &Command::Tab, 0);
    assert_eq!(sel(&d), (31, 31), "y");
    execute(&mut d, &Command::ShiftTab, 0);
    assert_eq!(sel(&d), (X_END, X_END));
    assert_eq!(d.text(), TABLE);
}

#[test]
fn v25_markup_mode_undo_boundary() {
    let mut d = doc("a", 1, 1);
    execute(&mut d, &ty("b"), 0);
    assert_eq!(d.text(), "ab");
    d.enter_markup_mode();
    d.undo();
    assert_eq!(d.text(), "ab", "fresh source history: undo does nothing");
    execute(&mut d, &ty("c"), 100);
    assert_eq!(d.text(), "abc");
    d.undo();
    assert_eq!(d.text(), "ab");
    d.redo();
    assert_eq!(d.text(), "abc");
    assert!(d.exit_markup_mode(200));
    d.undo();
    assert_eq!(d.text(), "ab");
    d.undo();
    assert_eq!(d.text(), "a");
    d.enter_markup_mode();
    assert!(
        !d.history().can_undo(),
        "re-entering starts an empty source history"
    );
}

#[test]
fn v26_unmodified_markup_round_trip() {
    let mut d = doc("a", 1, 1);
    execute(&mut d, &ty("b"), 0);
    d.enter_markup_mode();
    assert!(!d.exit_markup_mode(10));
    d.undo();
    assert_eq!(d.text(), "a");
}

#[test]
fn v27_backward_selection_italic() {
    let mut d = doc("abcd", 3, 1);
    execute(&mut d, &Command::ToggleFormat(InlineFormat::Italic), 0);
    assert_eq!(d.text(), "a*bc*d");
    assert_eq!(sel(&d), (4, 2));
    d.undo();
    assert_eq!(sel(&d), (3, 1));
}

#[test]
fn v28_empty_selection_format_intent() {
    let mut d = doc("ab", 1, 1);
    execute(&mut d, &Command::ToggleFormat(InlineFormat::Bold), 0);
    assert_eq!(d.text(), "ab");
    assert!(!d.is_dirty(), "intent alone is not dirty");
    execute(&mut d, &ty("X"), 0);
    assert_eq!(d.text(), "a**X**b");
    assert_eq!(sel(&d), (4, 4));
    // A consumed intent does not linger in another block.
    let mut d = doc("ab\n\ncd", 1, 1);
    execute(&mut d, &Command::ToggleFormat(InlineFormat::Bold), 0);
    d.set_selection(Selection::caret(6));
    execute(&mut d, &ty("Y"), 0);
    assert_eq!(d.text(), "ab\n\ncdY");
}

#[test]
fn d04_interactive_conversions_undo_once() {
    for (text, expect) in [
        ("```js", "```js\n\n```"),
        ("$$", "$$\n\n$$"),
        ("| a | b |", "| a | b |\n| --- | --- |\n|  |  |"),
        ("[toc]", "[TOC]\n\n"),
        ("---", "---\n\n---"),
        ("***", "***\n\n"),
    ] {
        let n = text.chars().count();
        let mut d = doc(text, n, n);
        execute(&mut d, &Command::Enter, 0);
        assert_eq!(d.text(), expect, "conversion of {text:?}");
        d.undo();
        assert_eq!(d.text(), text);
        assert_eq!(sel(&d), (n, n));
    }
}

#[test]
fn e09_typing_merge_rules() {
    let mut d = doc("", 0, 0);
    execute(&mut d, &ty("a"), 0);
    execute(&mut d, &ty("b"), 2000);
    execute(&mut d, &ty("c"), 4000);
    assert_eq!(d.history().undo_len(), 1, "≤3000 ms between keys merges");
    execute(&mut d, &ty("d"), 8000);
    assert_eq!(d.history().undo_len(), 2, ">3000 ms starts a new group");
    // 15 s cap on a group.
    let mut d = doc("", 0, 0);
    for i in 0..10 {
        execute(&mut d, &ty("x"), i * 2000);
    }
    assert_eq!(d.history().undo_len(), 2);
    // A selection move ends the group.
    let mut d = doc("", 0, 0);
    execute(&mut d, &ty("a"), 0);
    d.set_selection(Selection::caret(0));
    execute(&mut d, &ty("b"), 100);
    assert_eq!(d.history().undo_len(), 2);
}

#[test]
fn e10_new_edit_discards_redo() {
    let mut d = doc("", 0, 0);
    execute(&mut d, &ty("a"), 0);
    d.undo();
    assert!(d.history().can_redo());
    execute(&mut d, &ty("b"), 10_000);
    assert!(!d.history().can_redo());
}

#[test]
fn e15_read_only_blocks_mutation() {
    let mut d = doc("ab", 1, 1);
    d.set_read_only(true);
    assert_eq!(
        execute(&mut d, &ty("x"), 0),
        sumi_document::Outcome::ReadOnly
    );
    assert_eq!(
        execute(&mut d, &Command::SelectAll, 0),
        sumi_document::Outcome::SelectionChanged
    );
    assert_eq!(d.text(), "ab");
}

#[test]
fn f07_v48_dirty_tracks_written_content() {
    let mut d = doc("A", 1, 1);
    let snap = d.begin_save().unwrap();
    execute(&mut d, &ty("B"), 0);
    assert!(d.is_dirty());
    d.undo();
    d.finish_save(snap.fingerprint);
    assert!(!d.is_dirty(), "content equals what was written");
    execute(&mut d, &ty("C"), 10_000);
    let snap = d.begin_save().unwrap();
    execute(&mut d, &ty("D"), 20_000);
    d.finish_save(snap.fingerprint);
    assert!(
        d.is_dirty(),
        "edits made during the save keep the document dirty"
    );
}

#[test]
fn e02_backspace_structure() {
    // List item start → paragraph.
    vector("E02a", "- ab", (2, 2), Command::Backspace, "ab", (0, 0));
    // Quote start → exit quote.
    vector("E02b", "> ab", (2, 2), Command::Backspace, "ab", (0, 0));
    // Previous special block is selected first, deleted on the second press.
    let mut d = doc("---\n\nab", 5, 5);
    execute(&mut d, &Command::Backspace, 0);
    assert_eq!(d.text(), "---\n\nab");
    assert!(d.selection().block.is_some());
    execute(&mut d, &Command::Backspace, 0);
    assert_eq!(d.text(), "ab");
}

#[test]
fn e03_tab_in_lists() {
    vector(
        "E03a",
        "- a\n- b",
        (6, 6),
        Command::Tab,
        "- a\n  - b",
        (8, 8),
    );
    vector(
        "E03b",
        "- a\n  - b",
        (8, 8),
        Command::ShiftTab,
        "- a\n- b",
        (6, 6),
    );
    let mut d = doc("- a", 3, 3);
    assert_eq!(
        execute(&mut d, &Command::Tab, 0),
        sumi_document::Outcome::Hint("list.cannot_indent")
    );
    vector("E03c", "ab", (1, 1), Command::Tab, "a  b", (3, 3));
}

#[test]
fn heading_commands() {
    vector(
        "H1",
        "ab",
        (1, 1),
        Command::Block(BlockCommand::SetHeading(2)),
        "## ab",
        (4, 4),
    );
    vector(
        "H2",
        "## ab",
        (4, 4),
        Command::Block(BlockCommand::SetHeading(0)),
        "ab",
        (1, 1),
    );
    vector(
        "H3",
        "## ab",
        (4, 4),
        Command::Block(BlockCommand::PromoteHeading),
        "# ab",
        (3, 3),
    );
}

#[test]
fn b01_table_row_and_column_operations() {
    let mut d = doc(TABLE, X_END, X_END);
    execute(&mut d, &Command::Table(TableCommand::InsertColumnRight), 0);
    assert_eq!(
        d.text(),
        "| A |  | B |\n| --- | --- | --- |\n| x |  | y |\n\nz"
    );
    d.undo();
    assert_eq!(d.text(), TABLE);
    execute(
        &mut d,
        &Command::Table(TableCommand::Align(sumi_syntax::Align::Center)),
        0,
    );
    assert_eq!(d.text(), "| A | B |\n| :-: | --- |\n| x | y |\n\nz");
}
