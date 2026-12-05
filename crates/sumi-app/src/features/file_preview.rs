//! Non-Markdown file preview (`docs/design/interface.md#non-markdown-file-preview`):
//! text and code files open in a window of their own holding a read-only
//! code view (A5) with highlighting chosen by extension and line numbers;
//! other files are handed to the system's default application.
//!
//! A preview window has no document session: it never saves, never writes
//! drafts or backups, and its title is the file name.

use crate::commands::{OpenRecent, Run};
use crate::shell::state::AppState;
use gpui_kit::component::input::{Editor as CodeEditor, EditorState};
use gpui_kit::*;
use rust_i18n::t;
use std::path::{Path, PathBuf};
use sumi_workspace::{PreviewContent, is_markdown_path, preview_language, sniff_preview};

/// Whether opening `path` goes through the preview instead of a document
/// window: it is not Markdown and not a portable container.
pub fn is_preview_path(path: &Path, cx: &App) -> bool {
    !is_markdown_path(path)
        && AppState::get(cx)
            .persistence
            .container_format(path)
            .is_none()
}

/// The open preview windows.
#[derive(Default)]
struct Previews(Vec<(AnyWindowHandle, WeakEntity<FilePreview>)>);

impl Global for Previews {}

/// Opens a non-Markdown file: activates the window already previewing it,
/// otherwise reads it and shows it in a new preview window or hands it to
/// the system application.
///
/// # Errors
/// The file could not be read.
pub fn open(path: &Path, cx: &mut App) -> std::io::Result<()> {
    if let Some(handle) = preview_window(path, cx) {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return Ok(());
    }
    let bytes = std::fs::read(path)?;
    match sniff_preview(path, bytes) {
        PreviewContent::Text(text) => open_window(path.to_path_buf(), text, cx),
        PreviewContent::External => cx.open_with_system(path),
    }
    Ok(())
}

fn preview_window(path: &Path, cx: &mut App) -> Option<AnyWindowHandle> {
    let canonical = std::fs::canonicalize(path).ok();
    let previews = cx.default_global::<Previews>();
    previews.0.retain(|(_, view)| view.upgrade().is_some());
    let previews = previews.0.clone();
    previews.into_iter().find_map(|(handle, view)| {
        let p = view.upgrade()?.read(cx).path().to_path_buf();
        let same = p == path || canonical.as_ref().is_some_and(|c| *c == p);
        same.then_some(handle)
    })
}

fn open_window(path: PathBuf, text: String, cx: &mut App) {
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title(&path).into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(720.)),
            cx,
        ))),
        window_min_size: Some(size(px(400.), px(300.))),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        let view = cx.new(|cx| FilePreview::new(path, &text, window, cx));
        let handle = view.read(cx).state.read(cx).focus_handle(cx);
        handle.focus(window, cx);
        view
    });
    if let Ok((handle, view)) = opened {
        cx.default_global::<Previews>()
            .0
            .push((handle, view.downgrade()));
    }
}

/// "file name - app name" (`docs/design/interface.md#window-style-title-area`);
/// a preview is never dirty.
fn title(path: &Path) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{name} - {}", t!("app.name"))
}

/// The root view of a preview window.
pub struct FilePreview {
    path: PathBuf,
    state: Entity<EditorState>,
}

impl FilePreview {
    /// A read-only code view of `text`, highlighted by `path`'s extension.
    pub fn new(path: PathBuf, text: &str, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let language = preview_language(&path);
        let state = cx.new(|cx| {
            let mut s = EditorState::new(window, cx)
                .language(language)
                .line_number(true);
            s.set_value(text.to_owned(), window, cx);
            s.set_readonly(true, cx);
            s
        });
        window.set_window_title(&title(&path));
        Self { path, state }
    }

    /// The previewed file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    pub(crate) fn state(&self) -> &Entity<EditorState> {
        &self.state
    }

    /// The window-level commands that make sense without a document; the
    /// editing and saving commands have no target here.
    fn on_run(&mut self, Run(id): &Run, window: &mut Window, cx: &mut Context<'_, Self>) {
        match *id {
            "file.new" | "file.new_window" => cx.defer(crate::bootstrap::open_untitled),
            "file.open" => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                cx.spawn(async move |_, cx| {
                    if let Ok(Ok(Some(paths))) = paths.await {
                        cx.update(|cx| {
                            for p in paths {
                                crate::bootstrap::open_path(&p, None, cx);
                            }
                        });
                    }
                })
                .detach();
            }
            "file.close" => window.remove_window(),
            "view.fullscreen" => window.toggle_fullscreen(),
            _ => {}
        }
    }

    fn on_open_recent(
        &mut self,
        OpenRecent(path): &OpenRecent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let path = path.clone();
        cx.defer(move |cx| crate::bootstrap::open_path(&path, None, cx));
    }
}

impl Render for FilePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = &AppState::get(cx).theme;
        div()
            .id("sumi-file-preview")
            .size_full()
            .bg(crate::theme::hsla(theme.colors.background))
            .text_color(crate::theme::hsla(theme.colors.foreground))
            .on_action(cx.listener(Self::on_run))
            .on_action(cx.listener(Self::on_open_recent))
            .child(
                CodeEditor::new(&self.state)
                    .readonly(true)
                    .bordered(false)
                    .h_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{FilePreview, Previews, is_preview_path};
    use crate::shell::state::AppState;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::path::{Path, PathBuf};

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

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(state());
        });
    }

    fn previews(cx: &mut TestAppContext) -> Vec<PathBuf> {
        cx.update(|cx| {
            let views: Vec<_> = cx
                .default_global::<Previews>()
                .0
                .iter()
                .filter_map(|(_, v)| v.upgrade())
                .collect();
            views
                .into_iter()
                .map(|v| v.read(cx).path().to_path_buf())
                .collect()
        })
    }

    #[gpui_kit::test]
    fn code_view_is_read_only_with_language_and_text(cx: &mut TestAppContext) {
        init(cx);
        let (view, vcx) = cx.add_window_view(|window, cx| {
            FilePreview::new(PathBuf::from("data.json"), "{\"a\": 1}\n", window, cx)
        });
        vcx.update(|_, cx| {
            let state = view.read(cx).state().read(cx);
            assert!(!state.is_editable());
            assert_eq!(state.value().as_ref(), "{\"a\": 1}\n");
            assert_eq!(state.language_name().as_ref(), "json");
        });
        // Typing is rejected.
        vcx.simulate_input("x");
        vcx.update(|_, cx| {
            assert_eq!(
                view.read(cx).state().read(cx).value().as_ref(),
                "{\"a\": 1}\n"
            );
        });
    }

    #[gpui_kit::test]
    fn markdown_and_text_files_are_not_previewed(cx: &mut TestAppContext) {
        init(cx);
        cx.update(|cx| {
            for name in ["a.md", "a.txt", "README"] {
                assert!(!is_preview_path(Path::new(name), cx), "{name}");
            }
            for name in ["a.js", "a.json", "a.rs", "a.py", "a.png"] {
                assert!(is_preview_path(Path::new(name), cx), "{name}");
            }
        });
    }

    #[gpui_kit::test]
    fn opening_a_code_file_shows_one_preview_window(cx: &mut TestAppContext) {
        init(cx);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.rs");
        std::fs::write(&path, "fn main() {}\n").unwrap();

        cx.update(|cx| crate::bootstrap::open_path(&path, None, cx));
        cx.run_until_parked();
        assert_eq!(previews(cx), vec![path.clone()]);
        // No document window, so nothing can be saved or backed up.
        assert!(cx.read(|cx| AppState::get(cx).windows.is_empty()));
        let windows = cx.read(|cx| cx.windows().len());
        assert_eq!(windows, 1);

        // Opening it again activates the same window.
        cx.update(|cx| crate::bootstrap::open_path(&path, None, cx));
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| cx.windows().len()), 1);

        // Closing the window from the File menu.
        let handle = cx.read(|cx| cx.windows()[0]);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.dispatch_action(crate::commands::Run("file.close"));
        vcx.run_until_parked();
        assert!(cx.read(|cx| cx.windows().is_empty()));
    }
}
