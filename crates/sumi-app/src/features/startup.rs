//! Launching without file arguments, and remembering what the session
//! closed (`docs/design/product.md#startup-restoration`).

use crate::shell::state::AppState;
use gpui_kit::*;
use std::path::PathBuf;
use sumi_config::{ClosedSession, startup_plan};

fn load(cx: &App) -> ClosedSession {
    AppState::get(cx)
        .dirs
        .as_ref()
        .map(|d| ClosedSession::load(&d.state()))
        .unwrap_or_default()
}

fn store(state: &ClosedSession, cx: &App) {
    if let Some(dirs) = &AppState::get(cx).dirs {
        let _ = state.save(&dirs.state());
    }
}

/// Opens the windows of a launch without arguments per "On launch".
pub fn open(cx: &mut App) {
    let plan = startup_plan(&AppState::get(cx).prefs.file, &load(cx), |p| p.exists());
    crate::bootstrap::open_untitled(cx);
    let Some((handle, view)) = AppState::get(cx).windows.last().cloned() else {
        return;
    };
    // The first file takes the blank window, the others their own.
    for file in &plan.files {
        crate::bootstrap::open_path(file, Some(handle), cx);
    }
    if let Some(folder) = plan.folder {
        let _ = handle.update(cx, |_, window, cx| {
            view.update(cx, |v, cx| v.open_folder(folder, cx)).ok();
            window.activate_window();
        });
    }
}

/// A window closes: its folder is now the last closed folder, and with the
/// last window its file is what the session closed.
pub fn window_closing(file: Option<PathBuf>, folder: Option<PathBuf>, last: bool, cx: &mut App) {
    let mut state = load(cx);
    let before = state.clone();
    if folder.is_some() {
        state.folder = folder;
    }
    if last {
        state.files = file.into_iter().collect();
    }
    if state != before {
        store(&state, cx);
    }
}

/// The application quits with windows still open (macOS): all their files
/// count as closed together.
pub fn quitting(cx: &App) {
    let views: Vec<_> = AppState::get(cx)
        .windows
        .iter()
        .filter_map(|(_, v)| v.upgrade())
        .collect();
    if views.is_empty() {
        return;
    }
    let mut state = load(cx);
    state.files.clear();
    for view in &views {
        let v = view.read(cx);
        if let Some(p) = v.path(cx)
            && !state.files.contains(&p)
        {
            state.files.push(p);
        }
        if let Some(root) = v.folder(cx) {
            state.folder = Some(root);
        }
    }
    store(&state, cx);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::shell::state::AppState;
    use crate::shell::sync::canonical;
    use gpui_kit::TestAppContext;
    use sumi_config::prefs::Startup;

    #[gpui_kit::test]
    fn restores_the_last_closed_file_and_folder(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = &*canonical(dir.path());
        let notes = root.join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        let file = notes.join("a.md");
        std::fs::write(&file, "Hello\n").unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mut state = AppState::for_test(Some(root.join("app")));
            state.prefs.file.startup = Startup::RestoreAll;
            cx.set_global(state);
            super::window_closing(Some(file.clone()), Some(notes.clone()), true, cx);
            // A later window without a folder keeps the last closed folder.
            super::window_closing(Some(file.clone()), None, true, cx);
            super::open(cx);
            let windows = AppState::get(cx).windows.clone();
            assert_eq!(windows.len(), 1);
            let view = windows[0].1.upgrade().unwrap();
            assert_eq!(view.read(cx).path(cx), Some(file.clone()));
            assert_eq!(view.read(cx).folder(cx), Some(notes.clone()));
        });
    }

    #[gpui_kit::test]
    fn opens_the_specified_folder_or_a_blank_document(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = &*canonical(dir.path());
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mut state = AppState::for_test(None);
            state.prefs.file.startup = Startup::OpenFolder;
            state.prefs.file.startup_folder = Some(root.display().to_string());
            cx.set_global(state);
            super::open(cx);
            let folder = |cx: &gpui_kit::App| {
                let view = AppState::get(cx).windows.last().unwrap().1.upgrade();
                view.unwrap().read(cx).folder(cx)
            };
            assert_eq!(folder(cx).as_deref(), Some(root));
            cx.global_mut::<AppState>().prefs.file.startup_folder = Some("/missing/x".into());
            super::open(cx);
            assert_eq!(folder(cx), None);
        });
    }
}
