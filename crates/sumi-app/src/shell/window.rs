//! The window root view: menu bar (Classic style, A9), content viewport and
//! status bar (`docs/design/interface.md#region-composition`). It owns one
//! document session (`docs/design/workspace.md#window-model`) and handles
//! the application commands of that window.

use crate::commands::{OpenRecent, Run, SetTheme};
use crate::features::safety::{DocSafety, SafetyEvent};
use crate::features::status_bar::StatusBar;
use crate::session::DocSession;
use crate::shell::state::AppState;
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::*;
use rust_i18n::t;
use std::path::{Path, PathBuf};
use sumi_document::{BlockCommand, Command, InlineFormat};
use sumi_editor::{Editor, EditorEvent, Mode};
use sumi_persist::{PersistError, Session};

/// One application window.
pub struct SumiWindow {
    editor: Entity<Editor>,
    menu_bar: Option<Entity<AppMenuBar>>,
    status_bar: Entity<StatusBar>,
    safety: (Entity<DocSafety>, Subscription),
    show_status_bar: bool,
    _subscriptions: Vec<Subscription>,
}

impl SumiWindow {
    /// Creates the view for a document session.
    pub fn new(session: Session, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let width = f32::from(window.viewport_size().width);
        let style = crate::theme::editor_style(&AppState::get(cx).theme, width, cx);
        let editor = cx.new(|cx| Editor::new(DocSession(session), style, cx));
        let status_bar = cx.new(|cx| StatusBar::new(editor.clone(), cx));
        let menu_bar = (!cfg!(target_os = "macos")).then(|| AppMenuBar::new(cx));
        let safety = Self::new_safety(&editor, window, cx);
        let subs = vec![
            cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
                this.on_editor_event(ev, window, cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.refresh_style(window, cx)),
        ];
        let this = Self {
            editor,
            menu_bar,
            status_bar,
            safety,
            show_status_bar: true,
            _subscriptions: subs,
        };
        this.update_title(window, cx);
        this
    }

    /// Focuses the editor.
    pub fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        let handle = self.editor.read(cx).focus_handle(cx);
        handle.focus(window, cx);
    }

    /// The document path, if saved.
    pub fn path(&self, cx: &App) -> Option<PathBuf> {
        self.editor.read(cx).document().path().cloned()
    }

    /// Whether the window holds a never-edited blank untitled document.
    pub fn is_pristine(&self, cx: &App) -> bool {
        let doc = self.editor.read(cx).document();
        doc.path().is_none() && doc.is_empty() && !doc.history().can_undo()
    }

    /// Replaces the session (opening a file into a pristine window).
    pub fn replace_session(
        &mut self,
        session: Session,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let width = f32::from(window.viewport_size().width);
        let style = crate::theme::editor_style(&AppState::get(cx).theme, width, cx);
        let editor = cx.new(|cx| Editor::new(DocSession(session), style, cx));
        self._subscriptions[0] =
            cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
                this.on_editor_event(ev, window, cx);
            });
        self.status_bar
            .update(cx, |s, cx| s.set_editor(editor.clone(), cx));
        self.safety = Self::new_safety(&editor, window, cx);
        self.editor = editor;
        self.update_title(window, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn new_safety(
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (Entity<DocSafety>, Subscription) {
        let editor = editor.clone();
        let safety = cx.new(|cx| DocSafety::new(editor, window, cx));
        let sub = cx.subscribe_in(
            &safety,
            window,
            |this, _, ev: &SafetyEvent, window, cx| match ev {
                SafetyEvent::Saved => {
                    if let Some(p) = this.path(cx) {
                        cx.update_global::<AppState, _>(|s, _| s.record_recent(&p));
                        cx.defer(crate::bootstrap::refresh_menus);
                    }
                    this.update_title(window, cx);
                    cx.notify();
                }
                SafetyEvent::SaveFailed(detail) => {
                    let msg = t!("error.autosave_failed", name = this.display_name(cx)).to_string();
                    let ok = t!("dialog.ok").to_string();
                    drop(window.prompt(
                        PromptLevel::Warning,
                        &msg,
                        Some(detail),
                        &[ok.as_str()],
                        cx,
                    ));
                }
            },
        );
        (safety, sub)
    }

    /// Rebuilds menus after recent items or themes changed.
    pub fn reload_menus(&self, cx: &mut App) {
        if let Some(bar) = &self.menu_bar {
            bar.update(cx, |b, cx| b.reload(cx));
        }
    }

    /// Re-applies the theme snapshot (theme switch, window resize).
    pub fn refresh_style(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let width = f32::from(window.viewport_size().width);
        let style = crate::theme::editor_style(&AppState::get(cx).theme, width, cx);
        self.editor.update(cx, |e, cx| e.set_style(style, cx));
    }

    fn on_editor_event(
        &mut self,
        ev: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match ev {
            EditorEvent::Edited | EditorEvent::ModeChanged(_) => {
                self.update_title(window, cx);
                cx.notify();
            }
            EditorEvent::SelectionChanged | EditorEvent::Hint(_) => {}
        }
    }

    fn display_name(&self, cx: &App) -> String {
        self.path(cx)
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| t!("app.untitled").to_string())
    }

    /// Title: "file name - app name", `•` after the name when unsaved
    /// (`docs/design/interface.md#window-style-title-area`).
    fn update_title(&self, window: &mut Window, cx: &App) {
        let dirty = self.editor.read(cx).document().is_dirty();
        let marker = if dirty { " •" } else { "" };
        window.set_window_title(&format!(
            "{}{marker} - {}",
            self.display_name(cx),
            t!("app.name")
        ));
    }

    // ----- commands ---------------------------------------------------------

    fn on_run(&mut self, Run(id): &Run, window: &mut Window, cx: &mut Context<'_, Self>) {
        let id: &'static str = id;
        if let Some(cmd) = document_command(id) {
            self.editor.update(cx, |e, cx| {
                e.run(&cmd, cx);
            });
            return;
        }
        match id {
            "file.new" | "file.new_window" => cx.defer(crate::bootstrap::open_untitled),
            "file.open" => self.prompt_open(window, cx),
            "file.save" => self.after_composition(window, cx, |t, w, c| t.save(false, w, c)),
            "file.save_as" => self.after_composition(window, cx, |t, w, c| t.save(true, w, c)),
            "file.close" => self.after_composition(window, cx, Self::request_close),
            "file.reload" => {
                let safety = self.safety.0.clone();
                self.after_composition(window, cx, move |_, w, c| {
                    safety.update(c, |s, c| s.reload_from_disk(w, c));
                });
            }
            "file.clear_recent" => {
                cx.update_global::<AppState, _>(|s, _| {
                    s.recent.clear();
                    s.save_recent();
                });
                cx.defer(crate::bootstrap::refresh_menus);
            }
            "view.source_mode" => {
                self.editor.update(cx, |e, cx| {
                    let next = if e.mode() == Mode::Source {
                        Mode::Live
                    } else {
                        Mode::Source
                    };
                    e.set_mode(next, window, cx);
                });
            }
            "view.status_bar" => {
                self.show_status_bar = !self.show_status_bar;
                cx.notify();
            }
            "view.fullscreen" => window.toggle_fullscreen(),
            _ => {}
        }
    }

    /// Runs `f` once the platform input system has finished any IME
    /// composition: save, close, export and print never see half a candidate
    /// (`docs/design/editing.md#ime-composition`).
    pub fn after_composition(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) {
        if !self.editor.read(cx).has_composition() {
            f(self, window, cx);
            return;
        }
        self.editor
            .update(cx, |e, cx| e.request_end_composition(cx));
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            this.update_in(cx, |this, window, cx| f(this, window, cx))
                .ok();
        })
        .detach();
    }

    fn on_open_recent(
        &mut self,
        OpenRecent(path): &OpenRecent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let path = path.clone();
        let handle = window.window_handle();
        cx.defer(move |cx| crate::bootstrap::open_path(&path, Some(handle), cx));
    }

    fn on_set_theme(
        &mut self,
        SetTheme(id): &SetTheme,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let id = id.clone();
        window.defer(cx, move |window, cx| {
            crate::bootstrap::set_theme(&id, window, cx)
        });
    }

    fn prompt_open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        let handle = window.window_handle();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                cx.update(|cx| {
                    for p in paths {
                        crate::bootstrap::open_path(&p, Some(handle), cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Save / Save As (`docs/design/workspace.md#saving-autosave-recovery-external-conflicts`):
    /// commit the editing surface, show the save dialog when untitled or for
    /// Save As, write, and record the file as recent.
    pub fn save(&mut self, save_as: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |e, cx| e.commit_surface(cx));
        let has_path = self.path(cx).is_some();
        if save_as || !has_path {
            let dir = self
                .path(cx)
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default();
            let name = self
                .path(cx)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| {
                    sumi_persist::suggested_file_name(&t!("app.untitled"), &AppState::get(cx).prefs)
                });
            let rx = cx.prompt_for_new_path(&dir, Some(&name));
            cx.spawn_in(window, async move |this, cx| {
                if let Ok(Ok(Some(path))) = rx.await {
                    this.update_in(cx, |this, window, cx| this.write(Some(path), window, cx))
                        .ok();
                }
            })
            .detach();
        } else {
            self.write(None, window, cx);
        }
    }

    fn write(
        &mut self,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let persistence = AppState::get(cx).persistence.clone();
        let result = self.editor.update(cx, |e, _| {
            let Some(session) = e.host_mut().as_any_mut().downcast_mut::<DocSession>() else {
                return Err(PersistError::NoPath);
            };
            match &target {
                Some(path) => persistence.save_as(&mut session.0, path),
                None => persistence.save(&mut session.0),
            }
        });
        match result {
            Ok(()) => {
                self.safety.0.update(cx, |s, cx| s.saved(cx));
                if let Some(p) = self.path(cx) {
                    cx.update_global::<AppState, _>(|s, _| s.record_recent(&p));
                    // App-wide refreshes touch every window, this one included,
                    // so they run after the current update.
                    cx.defer(crate::bootstrap::refresh_menus);
                }
                self.update_title(window, cx);
                cx.notify();
                true
            }
            Err(err) => {
                let name = self.display_name(cx);
                let msg = t!("error.save_failed", name = name).to_string();
                let detail = format!("{} ({})", err, err.code());
                let ok = t!("dialog.ok").to_string();
                drop(window.prompt(
                    PromptLevel::Critical,
                    &msg,
                    Some(&detail),
                    &[ok.as_str()],
                    cx,
                ));
                false
            }
        }
    }

    /// Close with the unsaved-changes prompt
    /// (`docs/design/workspace.md#close-quit`): a clean or never-edited
    /// document closes directly; "Don't Save" leaves the file alone but
    /// keeps the draft for "Recover Unsaved Drafts".
    pub fn request_close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |e, cx| e.commit_surface(cx));
        let decision = self.with_session(cx, |s| sumi_persist::close_decision(s, false));
        if decision != Some(sumi_persist::CloseDecision::AskSave) {
            self.settle_and_close(window, cx);
            return;
        }
        let name = self.display_name(cx);
        let msg = t!("dialog.save_changes", name = name).to_string();
        let detail = t!("dialog.save_detail").to_string();
        let save = t!("dialog.save").to_string();
        let dont = t!("dialog.dont_save").to_string();
        let cancel = t!("dialog.cancel").to_string();
        let answer = window.prompt(
            PromptLevel::Warning,
            &msg,
            Some(&detail),
            &[save.as_str(), dont.as_str(), cancel.as_str()],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| match answer.await {
            Ok(0) => {
                this.update_in(cx, |this, window, cx| {
                    let has_path = this.path(cx).is_some();
                    if has_path {
                        if this.write(None, window, cx) {
                            // New edits during the save ask again (F16).
                            this.request_close(window, cx);
                        }
                    } else {
                        this.save(true, window, cx);
                    }
                })
                .ok();
            }
            Ok(1) => {
                this.update_in(cx, |this, window, cx| this.settle_and_close(window, cx))
                    .ok();
            }
            _ => {}
        })
        .detach();
    }

    fn with_session<R>(
        &self,
        cx: &mut App,
        f: impl FnOnce(&mut sumi_persist::Session) -> R,
    ) -> Option<R> {
        self.editor.update(cx, |e, _| {
            e.host_mut()
                .as_any_mut()
                .downcast_mut::<DocSession>()
                .map(|s| f(&mut s.0))
        })
    }

    /// Removes the draft of a clean document, keeps it otherwise, then
    /// closes the window.
    fn settle_and_close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let state = AppState::get(cx);
        if let Some(drafts) = state.drafts.clone() {
            let meta = state.draft_meta();
            self.with_session(cx, |s| sumi_persist::settle_draft(&drafts, s, &meta));
        }
        window.remove_window();
    }
}

/// Document commands reachable from menus and shortcuts.
fn document_command(id: &str) -> Option<Command> {
    use BlockCommand as B;
    Some(match id {
        "edit.select_block" => Command::SelectBlock,
        "edit.select_line" => Command::SelectLine,
        "edit.select_style" => Command::SelectStyleRange,
        "edit.select_word" => Command::SelectWord,
        "edit.delete_block" => Command::DeleteBlock,
        "edit.delete_line" => Command::DeleteLine,
        "edit.delete_style" => Command::DeleteStyleRange,
        "edit.delete_word" => Command::DeleteWord,
        "paragraph.heading1" => Command::Block(B::SetHeading(1)),
        "paragraph.heading2" => Command::Block(B::SetHeading(2)),
        "paragraph.heading3" => Command::Block(B::SetHeading(3)),
        "paragraph.heading4" => Command::Block(B::SetHeading(4)),
        "paragraph.heading5" => Command::Block(B::SetHeading(5)),
        "paragraph.heading6" => Command::Block(B::SetHeading(6)),
        "paragraph.paragraph" => Command::Block(B::SetHeading(0)),
        "paragraph.promote" => Command::Block(B::PromoteHeading),
        "paragraph.demote" => Command::Block(B::DemoteHeading),
        "paragraph.math_block" => Command::Block(B::InsertMathBlock),
        "paragraph.code_block" => Command::Block(B::InsertCodeBlock),
        "paragraph.quote" => Command::Block(B::ToggleQuote),
        "paragraph.ordered_list" => Command::Block(B::ToggleList { ordered: true }),
        "paragraph.unordered_list" => Command::Block(B::ToggleList { ordered: false }),
        "paragraph.task_list" => Command::Block(B::ToggleTaskList),
        "paragraph.indent" => Command::Tab,
        "paragraph.outdent" => Command::ShiftTab,
        "paragraph.insert_above" => Command::Block(B::InsertParagraphAbove),
        "paragraph.insert_below" => Command::Block(B::InsertParagraphBelow),
        "paragraph.link_reference" => Command::Block(B::InsertLinkReference),
        "paragraph.footnote" => Command::Block(B::InsertFootnote),
        "paragraph.horizontal_rule" => Command::Block(B::InsertHorizontalRule),
        "paragraph.toc" => Command::Block(B::InsertToc),
        "paragraph.front_matter" => Command::Block(B::InsertFrontMatter),
        "format.bold" => Command::ToggleFormat(InlineFormat::Bold),
        "format.italic" => Command::ToggleFormat(InlineFormat::Italic),
        "format.underline" => Command::ToggleFormat(InlineFormat::Underline),
        "format.code" => Command::ToggleFormat(InlineFormat::Code),
        "format.strikethrough" => Command::ToggleFormat(InlineFormat::Strikethrough),
        "format.highlight" => Command::ToggleFormat(InlineFormat::Highlight),
        "format.superscript" => Command::ToggleFormat(InlineFormat::Superscript),
        "format.subscript" => Command::ToggleFormat(InlineFormat::Subscript),
        "format.clear" => Command::ClearFormat,
        _ => return None,
    })
}

impl Render for SumiWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = &AppState::get(cx).theme;
        let bg = crate::theme::hsla(theme.colors.background);
        let fg = crate::theme::hsla(theme.colors.foreground);
        let mut root = div()
            .id("sumi-window")
            .size_full()
            .flex()
            .flex_col()
            .bg(bg)
            .text_color(fg)
            .on_action(cx.listener(Self::on_run))
            .on_action(cx.listener(Self::on_open_recent))
            .on_action(cx.listener(Self::on_set_theme));
        if let Some(bar) = &self.menu_bar {
            // The drawn menu bar (A9) fills its parent, so it gets a fixed row.
            root = root.child(div().flex_none().w_full().h(px(30.)).child(bar.clone()));
        }
        root = root.child(div().flex_1().min_h_0().child(self.editor.clone()));
        if self.show_status_bar {
            root = root.child(div().flex_none().w_full().child(self.status_bar.clone()));
        }
        root
    }
}
