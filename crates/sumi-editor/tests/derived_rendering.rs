//! Derived rendering in Live Preview (`docs/design/rendering.md`): math,
//! diagrams and code highlighting are rendered off the editing thread,
//! committed only for the current revision, and a rendered block shows its
//! source while the caret is inside it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext};
use std::time::Duration;
use sumi_document::{Document, DocumentId, EditRequest, EditSettings, Origin, Selection, TextEdit};
use sumi_editor::{DerivedInfo, DerivedKind, Editor, EditorStyle, RenderSettings};
use sumi_render::code::FenceOptions;
use sumi_text::FileFormat;

fn open<'a>(cx: &'a mut TestAppContext, text: &str) -> (Entity<Editor>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(sumi_editor::bindings());
    });
    let text = text.to_owned();
    let (editor, vcx) = cx.add_window_view(move |_, cx| {
        let mut settings = EditSettings::default();
        settings.parse.inline_math = true;
        let doc = Document::new(DocumentId(1), &text, FileFormat::default(), settings);
        let style = EditorStyle::from_app(cx);
        let mut e = Editor::new(doc, style, cx);
        e.set_render_settings(
            RenderSettings {
                fence: FenceOptions {
                    diagrams: true,
                    code_math: false,
                },
                ..RenderSettings::default()
            },
            cx,
        );
        e
    });
    vcx.update(|window, cx| {
        let focus = editor.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    vcx.run_until_parked();
    (editor, vcx)
}

fn view(editor: &Entity<Editor>, vcx: &mut VisualTestContext) -> Vec<DerivedInfo> {
    vcx.update(|_, cx| editor.update(cx, |e, _| e.derived_view()))
}

fn select(editor: &Entity<Editor>, vcx: &mut VisualTestContext, at: usize) {
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.select(Selection::caret(at), cx)));
    // Expansion follows after its 10 ms delay.
    vcx.executor().advance_clock(Duration::from_millis(20));
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn math_block_renders_an_image_and_shows_source_when_the_caret_enters(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "Intro\n\n$$\nx^2 + y^2\n$$\n\nEnd");
    let v = view(&editor, vcx);
    let math = v.iter().find(|i| i.kind == DerivedKind::Math).unwrap();
    assert!(math.image, "{v:?}");
    assert!(!math.source_shown && !math.pending && !math.error);

    // The caret enters the TeX: the source is shown above the kept preview.
    select(&editor, vcx, 10);
    let math = view(&editor, vcx)
        .into_iter()
        .find(|i| i.kind == DerivedKind::Math)
        .unwrap();
    assert!(math.source_shown && math.image);

    // Leaving collapses it again.
    select(&editor, vcx, 0);
    let math = view(&editor, vcx)
        .into_iter()
        .find(|i| i.kind == DerivedKind::Math)
        .unwrap();
    assert!(!math.source_shown);

    // Down from the paragraph above enters the rendered block.
    vcx.simulate_keystrokes("down");
    vcx.executor().advance_clock(Duration::from_millis(20));
    vcx.run_until_parked();
    let focus = vcx.update(|_, cx| editor.read(cx).selection().focus);
    assert!((10..=19).contains(&focus), "caret in the TeX, got {focus}");
    let math = view(&editor, vcx)
        .into_iter()
        .find(|i| i.kind == DerivedKind::Math)
        .unwrap();
    assert!(math.source_shown);
}

#[gpui_kit::test]
fn inline_math_and_errors(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "a $x^2$ b\n\n$$\n\\frac{\n$$\n");
    let math = view(&editor, vcx)
        .into_iter()
        .find(|i| i.kind == DerivedKind::Math)
        .unwrap();
    assert!(math.error && !math.image, "a syntax error keeps the source");
    let stats = vcx.update(|_, cx| editor.read(cx).derived_stats());
    assert!(stats.committed >= 2, "{stats:?}");
}

#[gpui_kit::test]
fn mermaid_fence_renders(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "Flow:\n\n```mermaid\nflowchart LR\n  A --> B\n```\n");
    let v = view(&editor, vcx);
    let d = v.iter().find(|i| i.kind == DerivedKind::Diagram).unwrap();
    assert!(d.image && !d.error && !d.source_shown, "{v:?}");

    // Editing the diagram re-renders after the 200 ms debounce; the old
    // preview stays meanwhile.
    select(&editor, vcx, 40);
    vcx.simulate_input(" --> C");
    let d = view(&editor, vcx)
        .into_iter()
        .find(|i| i.kind == DerivedKind::Diagram)
        .unwrap();
    assert!(d.source_shown && d.pending && d.image, "{d:?}");
    vcx.executor().advance_clock(Duration::from_millis(250));
    vcx.run_until_parked();
    let v = view(&editor, vcx);
    let d = v.iter().find(|i| i.kind == DerivedKind::Diagram).unwrap();
    assert!(d.image && !d.error && !d.pending, "{v:?}");
}

#[gpui_kit::test]
fn code_highlighting_produces_styled_runs(cx: &mut TestAppContext) {
    let (editor, vcx) = open(
        cx,
        "```rust\nfn main() { let x = \"s\"; }\n```\n\n```nosuchlang\nplain\n```\n",
    );
    let v = view(&editor, vcx);
    let code: Vec<_> = v.iter().filter(|i| i.kind == DerivedKind::Code).collect();
    assert_eq!(code.len(), 2);
    assert!(code[0].runs > 0, "{v:?}");
    assert_eq!(code[1].runs, 0, "unknown languages stay unhighlighted");
}

#[gpui_kit::test]
fn stale_results_are_dropped_after_an_edit(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "p\n");
    vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            let edit = |e: &Editor, at: std::ops::Range<usize>, text: &str| EditRequest {
                base_revision: e.document().revision(),
                edits: vec![TextEdit::new(at, text.to_owned())],
                selection_after: Selection::caret(0),
                origin: Origin::Command,
                merge: None,
                replaces_document: false,
            };
            // The first version starts rendering…
            let req = edit(e, 2..2, "\n$$\na\n$$\n");
            e.apply(req, cx).unwrap();
            e.flush_derived(cx);
            // …and is superseded before it finishes.
            let req = edit(e, 6..7, "b");
            e.apply(req, cx).unwrap();
            e.flush_derived(cx);
        });
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| editor.read(cx).document().text().to_owned()),
        "p\n\n$$\nb\n$$\n"
    );
    let stats = vcx.update(|_, cx| editor.read(cx).derived_stats());
    assert!(stats.dropped >= 1, "{stats:?}");
    let math = view(&editor, vcx)
        .into_iter()
        .find(|i| i.kind == DerivedKind::Math)
        .unwrap();
    assert!(math.image && !math.pending);
}

#[gpui_kit::test]
fn inline_formulas_render(cx: &mut TestAppContext) {
    let (editor, vcx) = open(
        cx,
        "Alpha $x^2$ beta \\(z_1\\) gamma $$y$$.\n\nSecond $a+b$ line.\n",
    );
    // The caret paragraph is the edited block: its formulas are debounced.
    vcx.executor().advance_clock(Duration::from_millis(150));
    vcx.run_until_parked();
    let v = view(&editor, vcx);
    let inline: Vec<_> = v
        .iter()
        .filter(|i| i.kind == DerivedKind::InlineMath)
        .collect();
    assert_eq!(inline.len(), 4, "{v:?}");
    assert!(inline.iter().all(|i| i.image && !i.pending), "{v:?}");
}

#[gpui_kit::test]
fn refresh_math_renders_again(cx: &mut TestAppContext) {
    let (editor, vcx) = open(cx, "a\n\n$$\nx\n$$\n");
    let committed = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| editor.update(cx, |e, cx| e.flush_derived(cx)));
        vcx.run_until_parked();
        vcx.update(|_, cx| editor.read(cx).derived_stats().committed)
    };
    let before = committed(vcx);
    vcx.update(|_, cx| editor.update(cx, |e, cx| e.refresh_math(cx)));
    assert!(committed(vcx) > before);
}
