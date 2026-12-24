#![allow(clippy::unwrap_used)]

use super::moved_path;
use crate::commands::Run;
use crate::shell::state::AppState;
use crate::shell::sync::canonical;
use crate::shell::window::SumiWindow;
use gpui_kit::{AnyWindowHandle, Entity, ExternalPaths, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};
use sumi_config::prefs::DropAction;

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(AppState::for_test(None));
        crate::bootstrap::open_untitled(cx);
    });
}

/// The most recently opened document window.
fn last(cx: &mut TestAppContext) -> (Entity<SumiWindow>, AnyWindowHandle) {
    cx.update(|cx| {
        let (handle, view) = AppState::get(cx).windows.last().cloned().unwrap();
        (view.upgrade().unwrap(), handle)
    })
}

fn open(path: &Path, cx: &mut TestAppContext) -> (Entity<SumiWindow>, AnyWindowHandle) {
    let handle = last(cx).1;
    cx.update(|cx| crate::bootstrap::open_path(path, Some(handle), cx));
    last(cx)
}

fn run(id: &'static str, handle: AnyWindowHandle, cx: &mut TestAppContext) {
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.run_until_parked();
    vcx.dispatch_action(Run(id));
    vcx.run_until_parked();
}

fn path_of(view: &Entity<SumiWindow>, cx: &mut TestAppContext) -> Option<PathBuf> {
    cx.read(|cx| view.read(cx).path(cx))
}

fn type_text(view: &Entity<SumiWindow>, text: &str, cx: &mut TestAppContext) {
    view.update(cx, |v, cx| v.type_for_test(text, cx));
}

fn file(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, "Hello\n").unwrap();
    p
}

#[test]
fn paths_follow_a_moved_folder() {
    let (from, to) = (Path::new("a/b"), Path::new("c"));
    assert_eq!(moved_path(from, from, to), Some("c".into()));
    assert_eq!(
        moved_path(Path::new("a/b/x.md"), from, to),
        Some(Path::new("c").join("x.md"))
    );
    assert_eq!(moved_path(Path::new("a/bc.md"), from, to), None);
}

#[gpui_kit::test]
fn move_to_keeps_unsaved_changes_and_undo_brings_the_file_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let from = file(root, "a.md");
    let target = root.join("sub");
    std::fs::create_dir_all(&target).unwrap();
    init(cx);
    let (view, handle) = open(&from, cx);
    type_text(&view, " world", cx);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| view.update(cx, |v, cx| v.move_file(&target, window, cx)));
    vcx.run_until_parked();
    let to = target.join("a.md");
    assert!(to.exists() && !from.exists());
    assert_eq!(path_of(&view, cx), Some(to.clone()));
    assert!(cx.read(|cx| view.read(cx).is_dirty_for_test(cx)));
    vcx.update(|window, cx| view.update(cx, |v, cx| assert!(v.save_for_test(window, cx))));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "Hello world\n");
    assert!(!from.exists(), "saving writes to the new place");
    // The sidebar's undo knows the move.
    let undone = view.update(cx, |v, cx| v.workspace.update(cx, |w, cx| w.undo(cx)));
    assert!(undone.is_ok() && from.exists());
}

#[gpui_kit::test]
fn save_all_saves_every_window_then_asks_for_untitled_ones(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let (a, b) = (file(root, "a.md"), file(root, "b.md"));
    init(cx);
    let (first, _) = open(&a, cx);
    let (second, _) = open(&b, cx);
    cx.update(crate::bootstrap::open_untitled);
    let (third, handle) = last(cx);
    for v in [&first, &second, &third] {
        type_text(v, "!", cx);
    }
    run("file.save_all", handle, cx);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "Hello!\n");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "Hello!\n");
    assert!(cx.did_prompt_for_new_path());
    let new = root.join("c.md");
    cx.simulate_new_path_selection(|_| Some(new.clone()));
    cx.run_until_parked();
    assert!(new.exists());
    assert_eq!(path_of(&third, cx), Some(new));
}

#[gpui_kit::test]
fn permanent_delete_confirms_twice_and_leaves_a_blank_document(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let a = file(root, "a.md");
    init(cx);
    let (view, handle) = open(&a, cx);
    run("file.delete", handle, cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Delete Permanently");
    cx.run_until_parked();
    assert!(a.exists(), "asks again first");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(a.exists());
    run("file.delete", handle, cx);
    for _ in 0..2 {
        cx.simulate_prompt_answer("Delete Permanently");
        cx.run_until_parked();
    }
    assert!(!a.exists());
    assert_eq!(path_of(&view, cx), None);

    // Read-Only Mode locks the file.
    let b = file(root, "b.md");
    let (_, handle) = open(&b, cx);
    run("view.read_only", handle, cx);
    run("file.delete", handle, cx);
    assert!(!cx.has_pending_prompt());
}

#[gpui_kit::test]
fn reopen_closed_file_goes_back_through_closed_windows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let (a, b) = (file(root, "a.md"), file(root, "b.md"));
    init(cx);
    let (_, first) = open(&a, cx);
    let (_, second) = open(&b, cx);
    run("file.close", second, cx);
    run("file.reopen_closed", first, cx);
    let (view, _) = last(cx);
    assert_eq!(path_of(&view, cx), Some(b.clone()));
    let count = |cx: &mut TestAppContext| cx.update(|cx| AppState::get(cx).windows.len());
    let before = count(cx);
    run("file.reopen_closed", first, cx);
    assert_eq!(count(cx), before, "everything is open");
}

#[gpui_kit::test]
fn reveal_in_sidebar_opens_the_folder_of_the_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let a = file(root, "a.md");
    init(cx);
    let (view, handle) = open(&a, cx);
    run("file.reveal_in_sidebar", handle, cx);
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.folder(cx).as_deref(), Some(root));
        assert!(v.show_sidebar);
        assert!(v.workspace.read(cx).rows().iter().any(|r| r.path == a));
    });
}

#[gpui_kit::test]
fn dropped_files_open_or_insert_links(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let (a, b) = (file(root, "a.md"), file(root, "b.md"));
    init(cx);
    let (view, handle) = open(&a, cx);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let drop = |vcx: &mut VisualTestContext, path: &Path| {
        let paths = ExternalPaths(vec![path.to_path_buf()].into());
        vcx.update(|window, cx| view.update(cx, |v, cx| v.on_drop_paths(&paths, window, cx)));
        vcx.run_until_parked();
    };
    cx.update(|cx| cx.global_mut::<AppState>().prefs.file.drop_markdown = DropAction::InsertLink);
    drop(&mut vcx, &b);
    let text = cx.read(|cx| view.read(cx).editor_text(cx));
    assert_eq!(text, "[b.md](b.md)Hello\n");
    cx.update(|cx| cx.global_mut::<AppState>().prefs.file.drop_markdown = DropAction::Open);
    drop(&mut vcx, &b);
    let (other, _) = last(cx);
    assert_eq!(path_of(&other, cx), Some(b));
    drop(&mut vcx, root);
    assert_eq!(
        cx.read(|cx| view.read(cx).folder(cx)).as_deref(),
        Some(root)
    );
}

/// A folder opened through a symbolic link: its documents still follow a
/// rename, and links to its files stay relative.
#[cfg(unix)]
#[gpui_kit::test]
fn symlinked_folders_match_their_documents(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = &*canonical(dir.path());
    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let linked = root.join("linked");
    std::os::unix::fs::symlink(&real, &linked).unwrap();
    let (a, b) = (file(&linked, "a.md"), file(&linked, "b.md"));
    init(cx);
    let (view, handle) = open(&a, cx);
    view.update(cx, |v, cx| v.open_folder(linked.clone(), cx));
    cx.run_until_parked();
    let row = real.join("a.md");
    assert!(cx.read(|cx| {
        let v = view.read(cx);
        v.path(cx) == Some(row.clone()) && v.workspace.read(cx).rows().iter().any(|r| r.path == row)
    }));
    let mut vcx = VisualTestContext::from_window(handle, cx);
    vcx.update(|window, cx| view.update(cx, |v, cx| v.insert_links(&[b], window, cx)));
    let text = cx.read(|cx| view.read(cx).editor_text(cx));
    assert_eq!(text, "[b.md](b.md)Hello\n");
}
