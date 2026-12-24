//! File-menu commands on the window's document
//! (`docs/design/workspace.md#create-rename-copy-move-delete`) and files
//! dropped into the window (`docs/design/settings.md#settings-each-group-interface-order`).

use super::SumiWindow;
use crate::features::drop::{self, DropStep};
use crate::features::sidebar::FilesView;
use crate::shell::state::AppState;
use crate::shell::sync::{canonical, same_file};
use gpui_kit::*;
use rust_i18n::t;
use std::path::{Path, PathBuf};
use sumi_workspace::{FileOpError, RecentKind};

/// "Reopen Closed File": the file closed last in this session, else the most
/// recent file that is not open.
fn reopen_closed(window: AnyWindowHandle, cx: &mut App) {
    let open: Vec<PathBuf> = AppState::get(cx)
        .windows
        .iter()
        .filter_map(|(_, v)| v.upgrade()?.read(cx).path(cx))
        .collect();
    let next = cx.update_global::<AppState, _>(|s, _| {
        let recent = s.recent_files();
        s.closed_files
            .reopen(recent.iter().map(PathBuf::as_path), |p| {
                !p.exists() || open.iter().any(|o| same_file(o, p))
            })
    });
    if let Some(path) = next {
        crate::bootstrap::open_path(&path, Some(window), cx);
    }
}

/// "Save All…": saves the unsaved documents of every window. Untitled ones
/// ask for a file name one after another; cancelling a dialog stops there.
fn save_all(cx: &mut App) {
    let windows = AppState::get(cx).windows.clone();
    let mut saved: Vec<PathBuf> = Vec::new();
    let mut untitled = Vec::new();
    for (handle, view) in windows {
        let Some(entity) = view.upgrade() else {
            continue;
        };
        let _ = handle.update(cx, |_, window, cx| {
            let path = entity.update(cx, |v, cx| {
                v.editor.update(cx, |e, cx| e.commit_surface(cx));
                (v.is_dirty(cx)).then(|| v.path(cx))
            });
            match path {
                Some(Some(p)) if saved.iter().any(|s| same_file(s, &p)) => {}
                Some(Some(p)) => {
                    entity.update(cx, |v, cx| {
                        v.after_composition(window, cx, |v, w, c| {
                            v.write(None, w, c);
                        });
                    });
                    saved.push(p);
                }
                Some(None) => untitled.push((handle, view)),
                None => {}
            }
        });
    }
    cx.spawn(async move |cx| {
        for (handle, view) in untitled {
            let asked = handle.update(cx, |_, window, cx| {
                window.activate_window();
                view.update(cx, |v, cx| v.ask_save_path(cx)).ok()
            });
            let Ok(Some(asked)) = asked else {
                continue;
            };
            let Some(path) = asked.await else {
                break;
            };
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.write(Some(path), window, cx))
                    .ok();
            });
        }
    })
    .detach();
}

/// `current` after `from` became `to`: the entry itself or a folder above it.
fn moved_path(current: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = current.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rest)
    })
}

/// A file or folder was renamed or moved by Sumi: every window showing it
/// (or something inside it) follows.
pub fn path_moved(from: &Path, to: &Path, cx: &mut App) {
    let windows = AppState::get(cx).windows.clone();
    for (handle, view) in windows {
        let _ = handle.update(cx, |_, window, cx| {
            view.update(cx, |v, cx| {
                if let Some(p) = v.path(cx).and_then(|p| moved_path(&p, from, to)) {
                    v.relocate(p, window, cx);
                }
            })
            .ok();
        });
    }
    cx.update_global::<AppState, _>(|s, _| {
        if s.recent.contains(RecentKind::File, from) {
            s.recent.remove(RecentKind::File, from);
            s.record_recent(to);
            s.save_recent();
        }
    });
    crate::bootstrap::refresh_menus(cx);
}

/// A file was deleted from the File menu: its windows show a blank untitled
/// document, and unsaved changes stay in the draft backups.
fn path_deleted(path: &Path, cx: &mut App) {
    let windows = AppState::get(cx).windows.clone();
    for (handle, view) in windows {
        let Some(view) = view.upgrade() else {
            continue;
        };
        if view.read(cx).path(cx).as_deref() != Some(path) {
            continue;
        }
        let session = crate::bootstrap::untitled_session(cx);
        let _ = handle.update(cx, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.settle_draft(cx);
                v.replace_session(session, window, cx);
            });
        });
    }
    cx.update_global::<AppState, _>(|s, _| {
        s.recent.remove(RecentKind::File, path);
        s.save_recent();
    });
    crate::bootstrap::refresh_menus(cx);
}

impl SumiWindow {
    /// Runs one of the file commands; `false` when `id` is not one.
    pub(super) fn run_file_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        match id {
            "file.reopen_closed" => {
                let handle = window.window_handle();
                cx.defer(move |cx| reopen_closed(handle, cx));
            }
            "file.save_all" => cx.defer(save_all),
            "file.open_location" => {
                if let Some(path) = self.path(cx) {
                    cx.reveal_path(&path);
                }
            }
            "file.reveal_in_sidebar" => self.reveal_in_sidebar(cx),
            // Read-Only Mode locks operations on the file
            // (`docs/design/settings.md#read-only-unavailable-states`).
            "file.move_to" | "file.delete" if self.session_state(cx).read_only => {}
            "file.move_to" => self.prompt_move(window, cx),
            "file.delete" => self.prompt_delete(window, cx),
            _ => return false,
        }
        true
    }

    /// The document's file is now at `to`.
    fn relocate(&mut self, to: PathBuf, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.with_session(cx, |s| s.relocate(to));
        self.safety.0.update(cx, |s, cx| s.saved(cx));
        self.update_title(window, cx);
        cx.notify();
    }

    fn file_error(&self, err: &FileOpError, window: &mut Window, cx: &mut Context<'_, Self>) {
        let msg = t!("error.file_op_failed").to_string();
        let detail = format!("{err} ({})", err.code());
        let ok = t!("dialog.ok").to_string();
        drop(window.prompt(
            PromptLevel::Warning,
            &msg,
            Some(&detail),
            &[ok.as_str()],
            cx,
        ));
    }

    fn prompt_move(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.path(cx).is_none() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("dialog.move_here").to_string().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(dir) = paths.pop()
            {
                this.update_in(cx, |this, window, cx| this.move_file(&dir, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Moves the document's file into `dir`. Unsaved changes stay unsaved;
    /// the next save writes to the new place.
    fn move_file(&mut self, dir: &Path, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(from) = self.path(cx) else {
            return;
        };
        let moved = self
            .workspace
            .update(cx, |w, cx| w.move_to(std::slice::from_ref(&from), dir, cx));
        match moved {
            Ok(moves) => cx.defer(move |cx| {
                for (from, to) in moves {
                    path_moved(&from, &to, cx);
                }
            }),
            Err(err) => self.file_error(&err, window, cx),
        }
    }

    fn prompt_delete(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(path) = self.path(cx) else {
            return;
        };
        let msg = t!("dialog.delete_file", name = self.display_name(cx)).to_string();
        let detail = self
            .is_dirty(cx)
            .then(|| t!("dialog.delete_unsaved").to_string());
        let trash = t!("dialog.move_to_trash").to_string();
        let forever = t!("dialog.delete_permanently").to_string();
        let cancel = t!("dialog.cancel").to_string();
        let answer = window.prompt(
            PromptLevel::Warning,
            &msg,
            detail.as_deref(),
            &[trash.as_str(), forever.as_str(), cancel.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            this.update_in(cx, |this, window, cx| match choice {
                Ok(0) => {
                    let done = this.workspace.update(cx, |w, cx| w.trash(&path, cx));
                    this.deleted(path, done, window, cx);
                }
                Ok(1) => this.confirm_delete_permanently(path, window, cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// "Delete Permanently" has a confirmation of its own.
    fn confirm_delete_permanently(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = t!("dialog.delete_forever", name = self.display_name(cx)).to_string();
        let detail = t!("dialog.delete_forever_detail").to_string();
        let forever = t!("dialog.delete_permanently").to_string();
        let cancel = t!("dialog.cancel").to_string();
        let answer = window.prompt(
            PromptLevel::Critical,
            &msg,
            Some(&detail),
            &[forever.as_str(), cancel.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if matches!(answer.await, Ok(0)) {
                this.update_in(cx, |this, window, cx| {
                    let done = this
                        .workspace
                        .update(cx, |w, cx| w.delete_permanently(&path, cx));
                    this.deleted(path, done, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn deleted(
        &mut self,
        path: PathBuf,
        result: Result<(), FileOpError>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match result {
            Ok(()) => cx.defer(move |cx| path_deleted(&path, cx)),
            Err(err) => self.file_error(&err, window, cx),
        }
    }

    /// Shows the document's row in the file tree. A file outside the
    /// workspace opens its own folder as the workspace.
    fn reveal_in_sidebar(&mut self, cx: &mut Context<'_, Self>) {
        let Some(path) = self.path(cx) else {
            return;
        };
        let inside = self
            .workspace
            .read(cx)
            .root()
            .is_some_and(|r| path.starts_with(r));
        if !inside && let Some(dir) = path.parent() {
            self.open_folder(dir.to_path_buf(), cx);
        }
        self.show_sidebar = true;
        self.workspace.update(cx, |w, cx| w.reveal(&path, cx));
        self.sidebar.update(cx, |s, cx| {
            s.set_files_view(FilesView::Tree, cx);
            s.scroll_to_path(path, cx);
        });
        cx.notify();
    }

    // ----- drag and drop ----------------------------------------------------

    /// Files or folders dropped into the window.
    pub(super) fn on_drop_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let steps = drop::plan(paths.paths(), &AppState::get(cx).prefs.file, |p| p.is_dir());
        let handle = window.window_handle();
        let (mut links, mut imports) = (Vec::new(), Vec::new());
        let mut folder_used = false;
        for step in steps {
            match step {
                DropStep::OpenFolder(dir) if !folder_used => {
                    folder_used = true;
                    self.open_folder(dir, cx);
                }
                // A window has one workspace folder; more folders get more
                // windows.
                DropStep::OpenFolder(dir) => {
                    cx.defer(move |cx| crate::bootstrap::open_folder_window(dir, cx));
                }
                DropStep::OpenFile(path) => {
                    cx.defer(move |cx| crate::bootstrap::open_path(&path, Some(handle), cx));
                }
                DropStep::Import(path) => imports.push(path),
                DropStep::InsertLink(path) => links.push(path),
            }
        }
        if !imports.is_empty() {
            self.export
                .update(cx, |e, cx| e.import_files(imports, handle, cx));
        }
        if !links.is_empty() && !self.session_state(cx).read_only {
            self.after_composition(window, cx, move |this, window, cx| {
                this.insert_links(&links, window, cx);
            });
        }
        window.activate_window();
    }

    fn insert_links(&mut self, links: &[PathBuf], window: &mut Window, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |e, cx| e.commit_surface(cx));
        let dir = self
            .path(cx)
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let text = links
            .iter()
            .map(|p| drop::markdown_link(&canonical(p), dir.as_deref()))
            .collect::<Vec<_>>()
            .join(" ");
        let at = self.editor.read(cx).selection().focus;
        let end = at + text.chars().count();
        self.editor.update(cx, |e, cx| {
            if e.replace_ranges(vec![sumi_document::TextEdit::insert(at, text)], window, cx) {
                e.select(sumi_document::Selection::caret(end), cx);
            }
        });
        self.focus_editor(window, cx);
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
