//! Spell checking in the editor
//! (`docs/design/settings.md#spell-checking-dictionaries`): background
//! checks, stale results, correction and Source Code Mode.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::single_range_in_vec_init
)]

use gpui_kit::{
    Bounds, Entity, EntityInputHandler as _, Focusable as _, Modifiers, MouseButton,
    TestAppContext, VisualTestContext, point,
};
use std::sync::Arc;
use std::time::Duration;
use sumi_document::{Document, DocumentId, EditSettings, Selection};
use sumi_editor::{Editor, EditorStyle, Mode, SPELL_DELAY, SpellConfig};
use sumi_spell::{LanguageTag, SpellDictionary, UserDictionary, WordSet};
use sumi_text::FileFormat;

fn config(ignored: &[&str]) -> SpellConfig {
    let tag = LanguageTag::parse("en-US").unwrap();
    let dic = "6\nhello\nword\nhere\nnow\nand\na\n";
    let mut set = WordSet::default();
    for w in ignored {
        set.insert(w);
    }
    SpellConfig {
        dictionary: Arc::new(SpellDictionary::from_hunspell(tag, "SET UTF-8\n", dic).unwrap()),
        user: Arc::new(UserDictionary::empty("unused")),
        ignored: Arc::new(set),
    }
}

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
        let mut e = Editor::new(doc, style, cx);
        e.set_spelling(Some(config(&[])), cx);
        e
    });
    vcx.update(|window, cx| editor.read(cx).focus_handle(cx).focus(window, cx));
    settle(vcx);
    (editor, vcx)
}

/// Lets a scheduled check start and finish.
fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.executor().advance_clock(SPELL_DELAY);
    vcx.run_until_parked();
}

fn marks(editor: &Entity<Editor>, vcx: &mut VisualTestContext) -> Vec<String> {
    vcx.update(|_, cx| {
        let e = editor.read(cx);
        e.spelling_marks()
            .iter()
            .map(|m| {
                let shown = e.document().indexed().slice(m.range());
                assert_eq!(shown.replace('*', ""), m.word, "mark is on its word");
                m.word.clone()
            })
            .collect()
    })
}

fn text(editor: &Entity<Editor>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| editor.read(cx).document().text().to_owned())
}

fn caret(editor: &Entity<Editor>, at: usize, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.select(Selection::caret(at), cx)));
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn checks_after_the_delay_and_follows_edits(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "wrod here\n\n`codee` helo");
    assert_eq!(marks(&editor, vcx), ["wrod", "helo"]);
    // The marks move with the text before the next check runs.
    caret(&editor, 5, vcx);
    vcx.simulate_input("xyz ");
    assert_eq!(text(&editor, vcx), "wrod xyz here\n\n`codee` helo");
    assert_eq!(marks(&editor, vcx), ["wrod", "helo"]);
    // Typing restarts the delay.
    vcx.executor()
        .advance_clock(SPELL_DELAY - Duration::from_millis(1));
    vcx.run_until_parked();
    assert_eq!(marks(&editor, vcx), ["wrod", "helo"]);
    vcx.executor().advance_clock(Duration::from_millis(1));
    vcx.run_until_parked();
    assert_eq!(marks(&editor, vcx), ["wrod", "xyz", "helo"]);
    // The frame with underlines draws.
    vcx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn a_result_for_an_older_revision_is_dropped(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "here wrod");
    caret(&editor, 0, vcx);
    vcx.simulate_input("a ");
    // Edit again at the moment the check becomes due, before it can finish.
    vcx.executor().advance_clock(SPELL_DELAY);
    vcx.simulate_input("helo ");
    vcx.run_until_parked();
    assert_eq!(marks(&editor, vcx), ["wrod"], "ranges still match the text");
    settle(vcx);
    assert_eq!(marks(&editor, vcx), ["helo", "wrod"]);
}

#[gpui_kit::test]
fn turning_off_and_ignoring_apply_at_once(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "wrod and helo");
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| e.set_spelling(Some(config(&["wrod"])), cx));
    });
    assert_eq!(marks(&editor, vcx), ["helo"]);
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.set_spelling(None, cx)));
    assert!(marks(&editor, vcx).is_empty());
    settle(vcx);
    assert!(marks(&editor, vcx).is_empty());
    assert!(vcx.update(|_, cx| editor.read(cx).spell_target(cx).is_none()));
}

#[gpui_kit::test]
fn correction_is_one_undo_step(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "a **wr**od here");
    let source = text(&editor, vcx);
    caret(&editor, 5, vcx);
    let target = vcx
        .update(|_, cx| editor.read(cx).spell_target(cx))
        .unwrap();
    assert_eq!(target.mark.word, "wrod");
    let done = vcx.update(|window, cx| {
        editor.update(cx, |e, cx| e.correct_spelling(&target, "word", window, cx))
    });
    assert!(done);
    assert_eq!(text(&editor, vcx), "a **wo**rd here");
    settle(vcx);
    assert!(marks(&editor, vcx).is_empty());
    // The target belongs to the old revision now.
    let again = vcx.update(|window, cx| {
        editor.update(cx, |e, cx| e.correct_spelling(&target, "x", window, cx))
    });
    assert!(!again);
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.undo(window, cx)));
    assert_eq!(text(&editor, vcx), source);
    settle(vcx);
    assert_eq!(marks(&editor, vcx), ["wrod"]);
}

#[gpui_kit::test]
fn read_only_documents_are_checked_but_not_changed(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "wrod");
    let target = vcx
        .update(|_, cx| editor.read(cx).spell_target(cx))
        .unwrap();
    let done = vcx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_read_only(true, cx);
            e.correct_spelling(&target, "word", window, cx)
        })
    });
    assert!(!done);
    assert_eq!(text(&editor, vcx), "wrod");
    assert_eq!(marks(&editor, vcx), ["wrod"]);
}

#[gpui_kit::test]
fn right_click_moves_the_caret_unless_inside_the_selection(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "hello wrod here");
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    let at = vcx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            let b = e
                .bounds_for_range(8..8, Bounds::default(), window, cx)
                .unwrap();
            point(b.left(), b.center().y)
        })
    });
    let click = |vcx: &mut VisualTestContext| {
        vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        vcx.run_until_parked();
    };
    click(vcx);
    let (sel, target) = vcx.update(|_, cx| {
        let e = editor.read(cx);
        (e.selection(), e.spell_target(cx))
    });
    assert_eq!(sel, Selection::caret(8));
    assert_eq!(target.unwrap().mark.range(), 6..10);
    // Inside a selection it stays; the selection spans more than the word.
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.select(Selection::range(0, 15), cx)));
    vcx.run_until_parked();
    click(vcx);
    let (sel, target) = vcx.update(|_, cx| {
        let e = editor.read(cx);
        (e.selection(), e.spell_target(cx))
    });
    assert_eq!(sel, Selection::range(0, 15));
    assert!(target.is_none());
}

#[gpui_kit::test]
fn composition_postpones_the_check(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "wrod here");
    caret(&editor, 9, vcx);
    vcx.simulate_input(" helo ");
    vcx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "zh", None, window, cx);
        });
    });
    settle(vcx);
    assert_eq!(marks(&editor, vcx), ["wrod"]);
    vcx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            // Cancelled: no edit follows, the check still runs.
            e.replace_and_mark_text_in_range(None, "", None, window, cx);
        });
    });
    settle(vcx);
    assert_eq!(marks(&editor, vcx), ["wrod", "helo"]);
}

#[gpui_kit::test]
fn source_mode_checks_prose_and_corrects_in_its_history(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "# helo\n\n`codee`\n");
    vcx.update(|window, cx| editor.update(cx, |e, cx| e.set_mode(Mode::Source, window, cx)));
    vcx.run_until_parked();
    vcx.simulate_input("x");
    settle(vcx);
    let source = text(&editor, vcx);
    assert_eq!(source, "x# helo\n\n`codee`\n");
    assert_eq!(marks(&editor, vcx), ["x", "helo"]);
    // The word at the caret is still being typed; the other one is
    // underlined, and both are once the caret leaves.
    let shown =
        |vcx: &mut VisualTestContext| vcx.update(|_, cx| editor.read(cx).source_underlines(cx));
    assert_eq!(shown(vcx), vec![3..7]);
    vcx.simulate_keystrokes("down");
    vcx.run_until_parked();
    assert_eq!(shown(vcx), [0..1, 3..7]);
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    caret(&editor, 4, vcx);
    let target = vcx
        .update(|_, cx| editor.read(cx).spell_target(cx))
        .unwrap();
    assert_eq!(target.mark.word, "helo");
    let done = vcx.update(|window, cx| {
        editor.update(cx, |e, cx| e.correct_spelling(&target, "hello", window, cx))
    });
    assert!(done);
    vcx.run_until_parked();
    assert_eq!(text(&editor, vcx), "x# hello\n\n`codee`\n");
    assert_eq!(shown(vcx), vec![0..1]);
    vcx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    vcx.run_until_parked();
    assert_eq!(text(&editor, vcx), source);
}

/// Prints how long the editing thread and the background check take for a
/// 1 MiB document (`cargo test --release -- --ignored --nocapture`).
#[gpui_kit::test]
#[ignore = "measurement"]
fn measure_large_document(cx: &mut TestAppContext) {
    let para = "The quick **brown** fox jumps over teh lazy dog, and `code` stays out.\n\n";
    let body = para.repeat((1 << 20) / para.len());
    let doc = Document::new(
        DocumentId(1),
        &body,
        FileFormat::default(),
        EditSettings::default(),
    );
    let _ = cx;
    let t = std::time::Instant::now();
    let job = (doc.indexed().clone(), doc.tree().clone());
    println!("snapshot on the editing thread: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let opts = doc.settings().parse.clone();
    let config = config(&[]);
    let n: usize = sumi_document::prose::prose_blocks(&job.1, &job.0, &opts)
        .map(|b| config.checker().check(&b.text, &[]).len())
        .sum();
    println!("background check: {n} marks in {:?}", t.elapsed());
}
