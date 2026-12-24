//! Menu commands of the editing tools, driven through the window.

#![allow(clippy::unwrap_used)]

use super::clipboard::TestHtml;
use crate::commands::{MenuState, Run};
use crate::shell::state::AppState;
use crate::shell::window::SumiWindow;
use gpui_kit::{
    ClipboardEntry, ClipboardItem, Entity, Focusable as _, ImageFormat, TestAppContext,
    VisualTestContext,
};
use pretty_assertions::assert_eq;
use std::path::Path;
use sumi_document::Selection;
use sumi_editor::Mode;
use sumi_text::LineEnding;

fn setup<'a>(
    dir: &Path,
    text: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<SumiWindow>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(sumi_editor::bindings());
        let state = AppState::new(
            sumi_config::Preferences::default(),
            Some(sumi_config::AppDirs::at(dir.join("app"))),
            sumi_theme::ThemeRegistry::builtin(),
            sumi_workspace::RecentItems::default(),
            sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
            None,
        );
        let bindings = crate::commands::bindings(&state.keymap, cx);
        cx.bind_keys(bindings);
        cx.set_global(state);
    });
    let session = cx.update(|cx| {
        let s = cx.global_mut::<AppState>();
        let id = s.next_document_id();
        sumi_persist::Session::untitled(id, &s.prefs, sumi_document::EditSettings::default())
    });
    let (view, vcx) = cx.add_window_view(move |window, cx| SumiWindow::new(session, window, cx));
    let handle = vcx.update(|window, _| window.window_handle());
    let weak = view.downgrade();
    vcx.update(|window, cx| {
        cx.global_mut::<AppState>().windows.push((handle, weak));
        let focus = view.read(cx).editor_for_test().read(cx).focus_handle(cx);
        focus.focus(window, cx);
        if !text.is_empty() {
            view.update(cx, |v, cx| v.type_for_test(text, cx));
        }
    });
    vcx.run_until_parked();
    (view, vcx)
}

fn select(view: &Entity<SumiWindow>, a: usize, b: usize, vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        let editor = view.read(cx).editor_for_test();
        editor.update(cx, |e, cx| e.select(Selection::range(a, b), cx));
    });
    vcx.run_until_parked();
}

fn run(id: &'static str, vcx: &mut VisualTestContext) {
    vcx.dispatch_action(Run(id));
    vcx.run_until_parked();
}

fn text(view: &Entity<SumiWindow>, vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| view.read(cx).editor_text(cx))
}

fn clipboard(vcx: &mut VisualTestContext) -> String {
    vcx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text()))
        .unwrap_or_default()
}

fn state(view: &Entity<SumiWindow>, vcx: &mut VisualTestContext) -> MenuState {
    vcx.update(|_, cx| view.read(cx).menu_state(cx))
}

const PRIMARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

#[gpui_kit::test]
fn insert_table_dialog(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "", cx);
    // Default size: 3 columns, 4 rows including the header.
    let tools = vcx.update(|_, cx| view.read(cx).edit_tools_for_test());
    vcx.simulate_keystrokes(&format!("{PRIMARY}-t"));
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| tools.read(cx).table_dialog.is_some()));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| tools.read(cx).table_dialog.is_none()));
    let table = text(&view, vcx);
    let lines: Vec<&str> = table.trim_end().lines().collect();
    assert_eq!(lines.len(), 5, "{table}");
    assert_eq!(lines[1].matches('-').count() / 3, 3, "{table}");
    assert!(state(&view, vcx).table, "the caret is in the new table");
    // One undo step, and the editor has the focus again.
    vcx.dispatch_action(sumi_editor::Undo);
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), "");

    // Escape cancels.
    run("table.insert", vcx);
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.simulate_input("x");
    assert_eq!(text(&view, vcx), "x");

    // Values out of range are not accepted.
    run("table.insert", vcx);
    let dialog = vcx.update(|_, cx| tools.read(cx).table_dialog.as_ref().unwrap().0.clone());
    vcx.update(|window, cx| dialog.update(cx, |d, cx| d.set_for_test("41", "2", window, cx)));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), "x");
    vcx.update(|window, cx| dialog.update(cx, |d, cx| d.set_for_test("1", "2", window, cx)));
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert!(text(&view, vcx).contains('|'));
}

#[gpui_kit::test]
fn table_commands_and_shortcuts(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let table = "| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |";
    let (view, vcx) = setup(dir.path(), table, cx);
    select(&view, 26, 26, vcx);
    assert!(state(&view, vcx).table);
    vcx.simulate_keystrokes("alt-down");
    vcx.run_until_parked();
    assert!(text(&view, vcx).ends_with("| 3 | 4 |\n| 1 | 2 |"));
    run("table.delete_row", vcx);
    assert!(!text(&view, vcx).contains("| 1 | 2 |"));
    vcx.simulate_keystrokes(&format!("{PRIMARY}-enter"));
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx).lines().count(), 4);
    run("table.column_right", vcx);
    assert!(
        text(&view, vcx)
            .lines()
            .next()
            .unwrap()
            .matches('|')
            .count()
            == 4
    );
    run("table.delete", vcx);
    assert_eq!(text(&view, vcx).trim(), "");
    // Outside a table nothing happens, but Primary+Enter adds a paragraph.
    run("table.delete_column", vcx);
    assert_eq!(text(&view, vcx).trim(), "");
    vcx.simulate_input("p");
    vcx.simulate_keystrokes(&format!("{PRIMARY}-enter"));
    vcx.simulate_input("q");
    assert_eq!(text(&view, vcx).trim(), "p\n\nq");
}

#[gpui_kit::test]
fn copy_table_writes_source_and_html(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "> | a |\n> | - |\n> | 1 |", cx);
    select(&view, 4, 4, vcx);
    run("table.copy", vcx);
    assert_eq!(clipboard(vcx), "| a |\n| - |\n| 1 |");
    let html = vcx.update(|_, cx| cx.global::<TestHtml>().0.clone());
    assert!(html.contains("<table") && html.contains("<td"), "{html}");
}

#[gpui_kit::test]
fn copy_variants(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let source = "a **b** [c][r]\n\n[r]: https://e.com";
    let (view, vcx) = setup(dir.path(), source, cx);
    select(&view, 0, 14, vcx);
    vcx.simulate_keystrokes(&format!("{PRIMARY}-shift-c"));
    vcx.run_until_parked();
    assert_eq!(clipboard(vcx), "a **b** [c][r]");
    run("edit.copy_plain", vcx);
    assert_eq!(clipboard(vcx), "a b c");
    run("edit.copy_html", vcx);
    let html = clipboard(vcx);
    assert!(html.contains("<strong>b</strong>"), "{html}");
    assert!(html.contains("href=\"https://e.com\""), "{html}");
    assert!(
        !html.contains("<body") && !html.contains("<style"),
        "{html}"
    );
    run("edit.copy_without_style", vcx);
    assert_eq!(clipboard(vcx), "a b c");
    assert_eq!(vcx.update(|_, cx| cx.global::<TestHtml>().0.clone()), html);
    // Nothing selected: the clipboard stays.
    select(&view, 1, 1, vcx);
    run("edit.copy_markdown", vcx);
    assert_eq!(clipboard(vcx), "a b c");
    // The same commands work on the Source Code Mode selection.
    vcx.update(|window, cx| {
        let editor = view.read(cx).editor_for_test();
        editor.update(cx, |e, cx| {
            e.set_mode(Mode::Source, window, cx);
            e.select(Selection::range(2, 7), cx);
        });
    });
    vcx.run_until_parked();
    run("edit.copy_plain", vcx);
    assert_eq!(clipboard(vcx), "b");
}

#[gpui_kit::test]
fn paste_plain_is_literal_and_blocked_when_read_only(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "x", cx);
    vcx.write_to_clipboard(ClipboardItem::new_string("a\r\nb".into()));
    vcx.simulate_keystrokes(&format!("{PRIMARY}-shift-v"));
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), "xa\nb");
    run("view.read_only", vcx);
    for id in ["edit.paste_plain", "edit.line_ending_crlf", "table.insert"] {
        run(id, vcx);
    }
    assert_eq!(text(&view, vcx), "xa\nb");
    let tools = vcx.update(|_, cx| view.read(cx).edit_tools_for_test());
    assert!(vcx.update(|_, cx| tools.read(cx).table_dialog.is_none()));
}

#[gpui_kit::test]
fn copy_image_content(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("p.svg");
    std::fs::write(
        &svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"><rect width=\"4\" height=\"4\"/></svg>",
    )
    .unwrap();
    let source = format!("![p]({})", svg.display().to_string().replace('\\', "/"));
    let (view, vcx) = setup(dir.path(), &source, cx);
    select(&view, 0, 0, vcx);
    assert!(state(&view, vcx).image);
    run("edit.copy_image", vcx);
    let item = vcx.update(|_, cx| cx.read_from_clipboard()).unwrap();
    let Some(ClipboardEntry::Image(image)) = item.entries().first() else {
        panic!("no image: {item:?}");
    };
    assert_eq!(image.format, ImageFormat::Png);
    assert!(image.bytes.starts_with(b"\x89PNG"));
}

#[gpui_kit::test]
fn code_tools(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let source = "```rust\nfn a() {\nb();\nc();\n}\n```";
    let (view, vcx) = setup(dir.path(), source, cx);
    select(&view, 18, 18, vcx);
    assert!(state(&view, vcx).code);
    run("code.copy", vcx);
    assert_eq!(clipboard(vcx), "fn a() {\nb();\nc();\n}");
    run("code.auto_indent_selected", vcx);
    assert_eq!(
        text(&view, vcx),
        "```rust\nfn a() {\n    b();\nc();\n}\n```"
    );
    run("code.auto_indent_all", vcx);
    assert_eq!(
        text(&view, vcx),
        "```rust\nfn a() {\n    b();\n    c();\n}\n```"
    );
    vcx.dispatch_action(sumi_editor::Undo);
    vcx.dispatch_action(sumi_editor::Undo);
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), source);
}

#[gpui_kit::test]
fn line_endings_and_final_newline(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "a\nb", cx);
    run("edit.line_ending_crlf", vcx);
    assert_eq!(state(&view, vcx).line_ending, Some(LineEnding::Crlf));
    run("edit.line_ending_lf", vcx);
    assert_eq!(state(&view, vcx).line_ending, Some(LineEnding::Lf));
    let before = state(&view, vcx).final_newline;
    run("edit.final_newline", vcx);
    assert_eq!(state(&view, vcx).final_newline, !before);
    assert!(vcx.update(|_, cx| view.read(cx).is_dirty_for_test(cx)));
    assert_eq!(text(&view, vcx), "a\nb");
}

#[gpui_kit::test]
fn format_commands(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "see docs", cx);
    select(&view, 4, 8, vcx);
    vcx.simulate_keystrokes(&format!("{PRIMARY}-k"));
    vcx.simulate_input("u");
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), "see [docs](u)");
    run("format.link", vcx);
    vcx.simulate_input("v");
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), "see [docs](v)");
    select(&view, 0, 3, vcx);
    run("format.comment", vcx);
    assert_eq!(text(&view, vcx), "<!-- see --> [docs](v)");
    vcx.dispatch_action(sumi_editor::Undo);
    vcx.run_until_parked();
    select(&view, 0, 3, vcx);
    run("format.inline_math", vcx);
    assert_eq!(text(&view, vcx), "\\(see\\) [docs](v)");
    vcx.dispatch_action(sumi_editor::Undo);
    vcx.run_until_parked();
    select(&view, 0, 3, vcx);
    run("format.insert_image", vcx);
    assert_eq!(text(&view, vcx), "![see]() [docs](v)");
}

#[gpui_kit::test]
fn jumps_and_delete_work_on_both_surfaces(cx: &mut TestAppContext) {
    use sumi_editor::{Delete, MoveDocEnd, MoveDocStart, SelectAll};
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "ab\n\ncd", cx);
    for mode in [Mode::Live, Mode::Source] {
        vcx.update(|window, cx| {
            let editor = view.read(cx).editor_for_test();
            editor.update(cx, |e, cx| e.set_mode(mode, window, cx));
        });
        vcx.run_until_parked();
        let at = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|_, cx| {
                let editor = view.read(cx).editor_for_test();
                editor.read(cx).selected_range(cx)
            })
        };
        vcx.dispatch_action(MoveDocEnd);
        assert_eq!(at(vcx), 6..6, "{mode:?}");
        vcx.dispatch_action(MoveDocStart);
        assert_eq!(at(vcx), 0..0, "{mode:?}");
        vcx.dispatch_action(SelectAll);
        assert_eq!(at(vcx), 0..6, "{mode:?}");
        vcx.dispatch_action(MoveDocStart);
        run("edit.jump_selection", vcx);
        assert_eq!(at(vcx), 0..0, "{mode:?}");
    }
    vcx.dispatch_action(Delete);
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx), "b\n\ncd");
}

/// Right click opens the menu for the clicked position; its entries dispatch
/// the menu commands.
#[gpui_kit::test]
fn context_menu_opens_and_closes(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};
    let dir = tempfile::tempdir().unwrap();
    let (view, vcx) = setup(dir.path(), "ab\n\ncd", cx);
    select(&view, 0, 0, vcx);
    let at = vcx.update(|window, _| {
        let size = window.viewport_size();
        point(size.width / 2., size.height / 2.)
    });
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    let caret = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let editor = view.read(cx).editor_for_test();
            editor.read(cx).selection().focus
        })
    };
    assert_eq!(caret(vcx), 6, "the caret follows the right click");
    let focused = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            let editor = view.read(cx).editor_for_test();
            editor.read(cx).focus_handle(cx).is_focused(window)
        })
    };
    assert!(!focused(vcx), "the menu has the focus");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(focused(vcx));
    // The menu command column runs on the document: last entry, Delete Block.
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    vcx.run_until_parked();
    vcx.simulate_keystrokes("up enter");
    vcx.run_until_parked();
    assert_eq!(text(&view, vcx).trim(), "ab");
}
