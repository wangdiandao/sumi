#![allow(clippy::unwrap_used)]

use crate::commands::Run;
use crate::features::preferences;
use crate::shell::state::AppState;
use crate::shell::window::SumiWindow;
use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use sumi_config::Preferences;
use sumi_config::prefs::FileFilterMode;

fn setup(cx: &mut TestAppContext) -> (Entity<SumiWindow>, AnyWindowHandle) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(AppState::for_test(None));
        crate::bootstrap::open_untitled(cx);
        AppState::get(cx).windows[0].clone()
    });
    (view.upgrade().unwrap(), handle)
}

fn set(cx: &mut TestAppContext, change: impl FnOnce(&mut Preferences)) {
    cx.update(|cx| preferences::update(cx, change));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn dark_theme_follows_the_system(cx: &mut TestAppContext) {
    setup(cx);
    let theme = |cx: &mut TestAppContext| cx.read(|cx| AppState::get(cx).theme_id.clone());
    let system = |dark: bool, cx: &mut TestAppContext| {
        cx.update(|cx| crate::bootstrap::system_appearance_changed(dark, cx));
    };
    set(cx, |p| {
        p.appearance.theme = "zhiye".into();
        p.appearance.dark_theme = "moye".into();
    });
    system(true, cx);
    assert_eq!(theme(cx), "zhiye", "off by default");
    set(cx, |p| p.appearance.separate_dark_theme = true);
    assert_eq!(theme(cx), "moye", "applies at once");
    // The Themes menu changes the theme that is showing.
    cx.update(|cx| crate::bootstrap::set_theme("qingkan", cx));
    assert_eq!(theme(cx), "qingkan");
    system(false, cx);
    assert_eq!(theme(cx), "zhiye", "the original theme is restored");
    system(true, cx);
    assert_eq!(theme(cx), "qingkan");
}

#[gpui_kit::test]
fn mode_exit_buttons_and_centering_apply_live(cx: &mut TestAppContext) {
    let (view, handle) = setup(cx);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    let display = cx.read(|cx| view.read(cx).display_for_test());
    let buttons = |cx: &mut TestAppContext| cx.read(|cx| display.read(cx).exit_buttons(cx));
    assert!(buttons(cx).is_empty());
    vcx.dispatch_action(Run("view.typewriter_mode"));
    vcx.run_until_parked();
    let default = Preferences::default().editor;
    set(cx, |p| p.editor.show_mode_exit_button = true);
    assert_eq!(buttons(cx), ["view.typewriter_mode"]);
    assert!(vcx.debug_bounds("mode-exit").is_some(), "drawn");
    set(cx, |p| p.editor.show_mode_exit_button = false);
    assert!(buttons(cx).is_empty());
    let keep = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            view.read(cx)
                .editor_for_test()
                .read(cx)
                .typewriter_keeps_center()
        })
    };
    assert_eq!(keep(cx), default.typewriter_keep_center);
    set(cx, |p| {
        p.editor.typewriter_keep_center = !default.typewriter_keep_center;
    });
    assert_eq!(keep(cx), !default.typewriter_keep_center);
}

#[gpui_kit::test]
fn toolbar_and_word_count_commands_show_their_panels(cx: &mut TestAppContext) {
    let (view, handle) = setup(cx);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    assert!(
        vcx.debug_bounds("editor-toolbar").is_none(),
        "off by default"
    );
    vcx.dispatch_action(Run("view.toolbar"));
    vcx.dispatch_action(Run("view.word_count"));
    vcx.run_until_parked();
    let toolbar = vcx.debug_bounds("editor-toolbar").unwrap();
    let words = vcx.debug_bounds("word-count").unwrap();
    assert!(!toolbar.intersects(&words), "side by side");
    let state = cx.read(|cx| view.read(cx).session_state(cx));
    assert!(state.toolbar && state.word_count);
    // Source Code Mode hides both.
    vcx.dispatch_action(Run("view.source_mode"));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("editor-toolbar").is_none());
    assert!(vcx.debug_bounds("word-count").is_none());
}

#[gpui_kit::test]
fn file_tree_filters_apply_live(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.md", "b.xyz"] {
        std::fs::write(dir.path().join(name), "x\n").unwrap();
    }
    let (view, _) = setup(cx);
    view.update(cx, |v, cx| v.open_folder(dir.path().to_path_buf(), cx));
    cx.run_until_parked();
    let rows = |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).tree_names_for_test(cx));
    assert_eq!(rows(cx), ["a.md"]);
    set(cx, |p| p.file.file_tree_mode = FileFilterMode::All);
    assert_eq!(rows(cx), ["a.md", "b.xyz"]);
    set(cx, |p| {
        p.file.file_tree_mode = FileFilterMode::Custom;
        p.file.custom_globs = vec!["*.xyz".into()];
    });
    assert_eq!(rows(cx), ["b.xyz"]);
}

#[gpui_kit::test]
fn word_count_covers_document_and_selection(cx: &mut TestAppContext) {
    rust_i18n::set_locale("en-US");
    let (view, _) = setup(cx);
    set(cx, |p| p.appearance.reading_speed = 2);
    view.update(cx, |v, cx| v.type_for_test("one two three four", cx));
    cx.run_until_parked();
    let (editor, words) = cx.read(|cx| {
        let v = view.read(cx);
        (v.editor_for_test(), v.word_count_for_test())
    });
    let row =
        |ix: usize, cx: &mut TestAppContext| cx.read(|cx| words.read(cx).rows(cx)[ix].clone());
    assert_eq!(row(0, cx)[1..], ["4", "–"], "nothing selected");
    editor.update(cx, |e, cx| {
        e.select(sumi_document::Selection::range(0, 7), cx);
    });
    assert_eq!(row(0, cx)[1..], ["4", "2"]);
    assert_eq!(row(1, cx)[2], "7");
    assert_eq!(row(3, cx)[1], "2 min", "uses the reading speed");
    // Clicking the status bar figure cycles through the four figures.
    let label = |cx: &mut TestAppContext| cx.read(|cx| words.read(cx).label(cx));
    let first = label(cx);
    for expected_changed in [true, true, true, false] {
        words.update(cx, |w, cx| w.cycle(cx));
        assert_eq!(label(cx) != first, expected_changed);
    }
}

#[gpui_kit::test]
fn collapsible_outline_hides_sub_headings(cx: &mut TestAppContext) {
    let (view, _) = setup(cx);
    view.update(cx, |v, cx| v.type_for_test("# A\n\n## B\n\n# C\n", cx));
    cx.run_until_parked();
    let sidebar = cx.read(|cx| view.read(cx).sidebar_for_test());
    let rows = |cx: &mut TestAppContext| -> Vec<usize> {
        cx.read(|cx| {
            let rows = sidebar.read(cx).outline_rows(cx);
            rows.iter().map(|r| r.heading).collect()
        })
    };
    sidebar.update(cx, |s, cx| s.set_outline_expanded(false, cx));
    assert_eq!(rows(cx), [0, 1, 2], "flat by default");
    set(cx, |p| p.file.collapsible_outline = true);
    assert_eq!(rows(cx), [0, 2]);
    sidebar.update(cx, |s, cx| s.toggle_heading(0, cx));
    assert_eq!(rows(cx), [0, 1, 2]);
}

#[gpui_kit::test]
fn developer_tools_need_debugging(cx: &mut TestAppContext) {
    let (view, handle) = setup(cx);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let available =
        |cx: &mut TestAppContext| cx.read(|cx| view.read(cx).session_state(cx).inspector);
    assert!(!available(cx));
    set(cx, |p| p.general.debug = true);
    assert_eq!(available(cx), cfg!(debug_assertions));
    vcx.dispatch_action(Run("view.dev_tools"));
    vcx.run_until_parked();
}
