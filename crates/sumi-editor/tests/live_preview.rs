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
