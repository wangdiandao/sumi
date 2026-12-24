//! Live Preview UI tests: real editor entity in a headless GPUI window,
//! driven through the platform input handler and key bindings.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext};
use sumi_document::{Document, DocumentId, EditSettings};
use sumi_editor::{Editor, EditorStyle, Mode};
use sumi_text::FileFormat;

fn open<'a>(cx: &'a mut TestAppContext, text: &str) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(sumi_editor::bindings());
    });
    let text = text.to_owned();
    let (editor, vcx) = cx.add_window_view(move |_, cx| {
        let doc = Document::new(
            DocumentId(1),
            &text,
            FileFormat::default(),
            EditSettings::default(),
        );
        let style = EditorStyle::from_app(cx);
        Editor::new(doc, style, cx)
    });
    vcx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    vcx.run_until_parked();
    (editor, vcx)
}

fn text(editor: &Entity<Editor>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| editor.read(cx).document().text().to_owned())
}

#[gpui_kit::test]
fn typing_enter_and_undo(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "");
    vcx.simulate_input("Hello");
    assert_eq!(text(&editor, vcx), "Hello");
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("World");
    assert_eq!(text(&editor, vcx), "Hello\n\nWorld");
    vcx.simulate_keystrokes("backspace");
    assert_eq!(text(&editor, vcx), "Hello\n\nWorl");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.undo(window, cx)));
    vcx.run_until_parked();
    assert!(text(&editor, vcx).starts_with("Hello"));
}

#[gpui_kit::test]
fn arrows_move_by_grapheme_and_across_blocks(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "ab\n\ncd");
    vcx.simulate_keystrokes("right right right");
    vcx.run_until_parked();
    let focus = vcx.update(|_, cx| editor.read(cx).document().selection().focus);
    assert_eq!(
        focus, 4,
        "crossing the block gap lands at the next leaf start"
    );
    vcx.simulate_input("X");
    assert_eq!(text(&editor, vcx), "ab\n\nXcd");
}

#[gpui_kit::test]
fn ime_composition_commits_once(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "a");
    vcx.simulate_keystrokes("end");
    vcx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            use gpui_kit::EntityInputHandler as _;
            e.replace_and_mark_text_in_range(None, "zh", None, window, cx);
            assert_eq!(
                e.document().text(),
                "a",
                "candidate text stays out of the document"
            );
            e.replace_and_mark_text_in_range(None, "中", None, window, cx);
            e.replace_text_in_range(None, "中文", window, cx);
        });
    });
    assert_eq!(text(&editor, vcx), "a中文");
    let undo_len = vcx.update(|_, cx| editor.read(cx).document().history().undo_len());
    assert_eq!(undo_len, 1);
}

#[gpui_kit::test]
fn source_mode_round_trip(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "# T\n");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Source, window, cx)));
    vcx.run_until_parked();
    vcx.simulate_input("x");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Live, window, cx)));
    vcx.run_until_parked();
    let t = text(&editor, vcx);
    assert_eq!(t.len(), "# T\n".len() + 1, "{t:?}");
    vcx.update(|_, cx| {
        let doc = editor.read(cx).document();
        assert!(!doc.in_markup_mode());
        assert_eq!(doc.history().undo_len(), 1, "one full-text change");
    });
}

/// Find over the visible text, then Replace All through `replace_ranges`
/// (`docs/design/workspace.md#replace`): one undoable step.
fn replace_all(editor: &Entity<Editor>, vcx: &mut VisualTestContext, pattern: &str, with: &str) {
    vcx.update(|window, cx| {
        let corpus = editor.read(cx).search_corpus();
        let q = sumi_document::find::FindQuery {
            pattern: pattern.to_owned(),
            ..Default::default()
        };
        let reps = sumi_document::find::replacements_in(corpus.text(), &q, with).unwrap();
        let ranges: Vec<_> = reps.iter().map(|(r, _)| r.clone()).collect();
        let edits = corpus
            .to_doc(&ranges)
            .into_iter()
            .zip(reps)
            .map(|(r, (_, t))| sumi_document::TextEdit::new(r, t))
            .collect();
        editor.update(cx, |e, cx| assert!(e.replace_ranges(edits, window, cx)));
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn replace_all_in_live_preview_is_one_undo_step(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "a **bold** b bold\n\n```\nbold\n```\n");
    replace_all(&editor, vcx, "bold", "X");
    assert_eq!(text(&editor, vcx), "a **X** b X\n\n```\nX\n```\n");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.undo(window, cx)));
    vcx.run_until_parked();
    assert_eq!(text(&editor, vcx), "a **bold** b bold\n\n```\nbold\n```\n");
}

#[gpui_kit::test]
fn replace_all_in_source_mode_goes_through_the_code_editor(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "a **b** c **b**\n");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Source, window, cx)));
    vcx.run_until_parked();
    // Markup scope: the delimiters are searchable.
    replace_all(&editor, vcx, "**", "_");
    assert_eq!(text(&editor, vcx), "a _b_ c _b_\n");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Live, window, cx)));
    vcx.run_until_parked();
    assert_eq!(text(&editor, vcx), "a _b_ c _b_\n");
}

#[gpui_kit::test]
fn select_reveals_a_match(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "one\n\ntwo three\n");
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.select(sumi_document::Selection::range(9, 14), cx)
        });
    });
    vcx.run_until_parked();
    let sel = vcx.update(|_, cx| editor.read(cx).selection());
    assert_eq!((sel.start(), sel.end()), (9, 14));
}

fn completions(
    editor: &Entity<Editor>,
    vcx: &mut VisualTestContext,
) -> Option<(Vec<&'static str>, usize)> {
    vcx.run_until_parked();
    vcx.update(|_, cx| editor.read(cx).completions())
}

#[gpui_kit::test]
fn emoji_completion_inserts_the_selected_shortcode(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "");
    vcx.simulate_input("a :");
    assert_eq!(completions(&editor, vcx), None, "needs a letter");
    vcx.simulate_input("smile");
    let (names, selected) = completions(&editor, vcx).unwrap();
    assert_eq!((names[0], selected), ("smile", 0));
    // Arrows move in the list, not in the text; Enter confirms.
    vcx.simulate_keystrokes("down");
    assert_eq!(completions(&editor, vcx).unwrap().1, 1);
    vcx.simulate_keystrokes("up up");
    assert_eq!(completions(&editor, vcx).unwrap().1, names.len() - 1);
    vcx.simulate_keystrokes("down enter");
    assert_eq!(text(&editor, vcx), "a :smile:");
    assert_eq!(completions(&editor, vcx), None);
    // One undo step back to the typed text.
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.undo(window, cx)));
    assert_eq!(text(&editor, vcx), "a :smile");
}

#[gpui_kit::test]
fn emoji_completion_closes_and_never_applies_stale_results(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "");
    vcx.simulate_input(":ta");
    vcx.simulate_keystrokes("escape");
    assert_eq!(completions(&editor, vcx), None);
    vcx.simulate_input("d");
    assert!(completions(&editor, vcx).is_some());
    vcx.simulate_keystrokes("backspace");
    assert!(completions(&editor, vcx).is_some(), "deleting updates it");
    vcx.simulate_keystrokes("left");
    assert_eq!(completions(&editor, vcx), None, "moving away closes it");
    vcx.simulate_keystrokes("end");
    vcx.simulate_input("d");
    vcx.simulate_keystrokes("tab");
    assert!(text(&editor, vcx).starts_with(':') && text(&editor, vcx).ends_with(':'));
}

#[gpui_kit::test]
fn emoji_completion_stays_out_of_code_and_times(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "```\n\n```");
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.select(sumi_document::Selection::caret(4), cx);
        });
    });
    vcx.simulate_input(":smile");
    assert_eq!(completions(&editor, vcx), None);
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.run(&sumi_document::Command::SelectAll, cx);
        });
    });
    vcx.simulate_input("10:30");
    assert_eq!(completions(&editor, vcx), None);
    vcx.update(|_, cx| editor.update(cx, |e, _| e.set_emoji_autocomplete(false)));
    vcx.simulate_input(" :smile");
    assert_eq!(completions(&editor, vcx), None, "switched off");
}
