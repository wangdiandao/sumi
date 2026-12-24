//! Display modes on the real editor entity: Read-Only Mode, Focus Mode and
//! Typewriter Mode (`docs/design/interface.md#display-modes-zoom-preview`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use gpui_kit::{
    Entity, Focusable as _, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px,
};
use sumi_document::{Document, DocumentId, EditSettings, Selection};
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
        Editor::new(doc, EditorStyle::from_app(cx), cx)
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

fn to_end(editor: &Entity<Editor>, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            let len = e.document().len();
            e.select(Selection::caret(len), cx);
        });
    });
}

#[gpui_kit::test]
fn read_only_blocks_edits_but_not_navigation(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "- [ ] task\n\nab");
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.set_read_only(true, cx)));
    to_end(&editor, vcx);
    vcx.simulate_input("X");
    vcx.simulate_keystrokes("backspace enter");
    assert_eq!(text(&editor, vcx), "- [ ] task\n\nab", "typing is blocked");
    // Navigation and selection still work.
    vcx.simulate_keystrokes("shift-left");
    let sel = vcx.update(|_, cx| editor.read(cx).document().selection());
    assert_eq!(sel.start() + 1, sel.end());
    // Task checkbox toggling is a document command and is refused too.
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            e.select(Selection::caret(3), cx);
            e.run(
                &sumi_document::Command::Block(sumi_document::BlockCommand::ToggleTaskList),
                cx,
            );
        });
    });
    assert_eq!(text(&editor, vcx), "- [ ] task\n\nab");
    // Source Code Mode honors the lock as well.
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Source, window, cx)));
    vcx.run_until_parked();
    vcx.simulate_input("Y");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Live, window, cx)));
    vcx.run_until_parked();
    assert_eq!(text(&editor, vcx), "- [ ] task\n\nab");
    // Releasing the lock allows editing again.
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.set_read_only(false, cx)));
    vcx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    to_end(&editor, vcx);
    vcx.simulate_input("X");
    assert_eq!(text(&editor, vcx), "- [ ] task\n\nabX");
}

#[gpui_kit::test]
fn focus_mode_is_presentation_only(cx: &mut TestAppContext) {
    let source = "# Title\n\nFirst ![img](a.png)\n\n```rust\nlet a = 1;\nlet b = 2;\n```\n\nLast";
    let (editor, vcx) = open(cx, source);
    let before = vcx.update(|_, cx| editor.read(cx).search_corpus());
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.set_focus_mode(true, cx)));
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| editor.read(cx).focus_mode()));
    // Move through every block (code lines included) with Focus Mode on.
    for _ in 0..12 {
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
    }
    assert_eq!(text(&editor, vcx), source, "content unchanged");
    let after = vcx.update(|_, cx| editor.read(cx).search_corpus());
    assert_eq!(
        format!("{before:?}"),
        format!("{after:?}"),
        "search sees the same text"
    );
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.set_focus_mode(false, cx)));
    vcx.run_until_parked();
    assert!(!vcx.update(|_, cx| editor.read(cx).focus_mode()));
}

#[gpui_kit::test]
fn typewriter_pauses_on_user_scroll_until_input(cx: &mut TestAppContext) {
    let long: String = (0..80).map(|i| format!("line {i}\n\n")).collect();
    let (editor, vcx) = open(cx, &long);
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.set_typewriter_mode(true, true, cx)));
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| editor.read(cx).typewriter_mode()));
    vcx.simulate_event(ScrollEvent {
        position: point(px(100.), px(100.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-200.))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| editor.read(cx).typewriter_paused()));
    // Mouse movement does not resume centering; content input does.
    vcx.simulate_mouse_move(point(px(120.), px(140.)), None, Modifiers::default());
    assert!(vcx.update(|_, cx| editor.read(cx).typewriter_paused()));
    vcx.simulate_input("x");
    assert!(!vcx.update(|_, cx| editor.read(cx).typewriter_paused()));
}
