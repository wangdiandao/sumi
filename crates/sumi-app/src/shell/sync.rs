//! Same-document synchronization between windows
//! (`docs/design/workspace.md#same-document-synchronization`): the focused
//! window is the edit source; its edits go to the other windows showing the
//! same file as incremental messages (document path, edit), replayed through
//! their own undo stacks with origin "window sync", and a debounced full-text
//! message makes the content eventually consistent.

use crate::shell::state::AppState;
use crate::shell::window::SumiWindow;
use gpui_kit::{AnyWindowHandle, App, Entity, EntityId};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Debounce of the full-text compensation.
pub const FULL_SYNC_DELAY: Duration = Duration::from_millis(500);

/// `path` with symbolic links resolved, the form document paths have; the
/// path itself when it cannot be resolved.
pub fn canonical(path: &Path) -> PathBuf {
    sumi_persist::FileSystem::canonicalize(&sumi_persist::StdFs, path)
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Whether two paths name the same file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// The other windows showing `path`.
pub fn peers(
    path: &Path,
    except: EntityId,
    cx: &App,
) -> Vec<(AnyWindowHandle, Entity<SumiWindow>)> {
    AppState::get(cx)
        .windows
        .iter()
        .filter_map(|(handle, view)| {
            let view = view.upgrade()?;
            if view.entity_id() == except {
                return None;
            }
            let p = view.read(cx).path(cx)?;
            same_file(&p, path).then_some((*handle, view))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::shell::state::AppState;
    use crate::shell::window::SumiWindow;
    use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
    use std::path::Path;

    fn state() -> AppState {
        AppState::new(
            sumi_config::Preferences::default(),
            None,
            sumi_theme::ThemeRegistry::builtin(),
            sumi_workspace::RecentItems::default(),
            sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
            None,
        )
    }

    fn open(path: &Path, cx: &mut TestAppContext) -> (Entity<SumiWindow>, AnyWindowHandle) {
        let session = cx.update(|cx| {
            let s = cx.global_mut::<AppState>();
            let id = s.next_document_id();
            s.persistence
                .open(
                    id,
                    path,
                    &sumi_persist::LoadOptions::from_prefs(&s.prefs),
                    sumi_document::EditSettings::default(),
                )
                .unwrap()
                .0
        });
        let (view, vcx) =
            cx.add_window_view(move |window, cx| SumiWindow::new(session, window, cx));
        let handle = vcx.update(|window, _| window.window_handle());
        let weak = view.downgrade();
        cx.update(|cx| cx.global_mut::<AppState>().windows.push((handle, weak)));
        (view, handle)
    }

    fn text(view: &Entity<SumiWindow>, cx: &mut TestAppContext) -> String {
        cx.read(|cx| view.read(cx).editor_text(cx))
    }

    #[gpui_kit::test]
    fn edits_and_saves_reach_the_other_window(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, "Hello\n").unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(state());
        });
        let (first, h1) = open(&path, cx);
        let (second, _) = open(&path, cx);

        let mut vcx = VisualTestContext::from_window(h1, cx);
        vcx.update(|_, cx| first.update(cx, |w, cx| w.type_for_test(" world", cx)));
        vcx.run_until_parked();
        assert_eq!(text(&first, cx), "Hello world\n");
        assert_eq!(text(&second, cx), "Hello world\n", "increment replayed");

        // Saving the first window leaves the second clean without a write.
        vcx.update(|window, cx| first.update(cx, |w, cx| assert!(w.save_for_test(window, cx))));
        vcx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Hello world\n");
        assert!(cx.read(|cx| !second.read(cx).is_dirty_for_test(cx)));
    }

    /// A failed save shows the banner and keeps the document unsaved; the
    /// next successful save clears it.
    #[gpui_kit::test]
    fn failed_save_shows_the_banner(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("gone");
        std::fs::create_dir_all(&sub).unwrap();
        let path = sub.join("a.md");
        std::fs::write(
            &path, "A
",
        )
        .unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(state());
        });
        let (view, handle) = open(&path, cx);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|_, cx| view.update(cx, |w, cx| w.type_for_test("B", cx)));
        std::fs::remove_dir_all(&sub).unwrap();
        vcx.update(|window, cx| view.update(cx, |w, cx| assert!(!w.save_for_test(window, cx))));
        assert!(cx.read(|cx| view.read(cx).save_error_for_test().is_some()));
        assert!(cx.read(|cx| view.read(cx).is_dirty_for_test(cx)));
        std::fs::create_dir_all(&sub).unwrap();
        vcx.update(|window, cx| view.update(cx, |w, cx| assert!(w.save_for_test(window, cx))));
        assert!(cx.read(|cx| view.read(cx).save_error_for_test().is_none()));
    }
}
