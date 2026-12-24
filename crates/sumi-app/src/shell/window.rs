//! The window root view: menu bar (Classic style, A9), content viewport and
//! status bar (`docs/design/interface.md#region-composition`). It owns one
//! document session (`docs/design/workspace.md#window-model`) and handles
//! the application commands of that window.

mod files;
pub use files::path_moved;

use crate::commands::{ExportWith, MenuState, OpenRecent, Run, SetTheme};
use crate::features::display::DisplayModes;
use crate::features::editing::{EditTools, context_menu};
use crate::features::export::{ExportPanel, ExportRequest};
use crate::features::find_bar::{FindBar, FindBarEvent};
use crate::features::quick_open::{QuickOpen, QuickOpenEvent};
use crate::features::safety::{DocSafety, SafetyEvent};
use crate::features::sidebar::{
    DEFAULT_WIDTH, FilesView, NARROW_WIDTH, Sidebar, SidebarEvent, SidebarTab,
};
use crate::features::spelling::menu::{self as spelling, SpellingAction};
use crate::features::spelling::window::WindowSpelling;
use crate::features::status_bar::StatusBar;
use crate::features::word_count::WordCount;
use crate::features::workspace::Workspace;
use crate::session::DocSession;
use crate::shell::state::AppState;
use gpui_kit::component::menu::{AppMenuBar, ContextMenuExt as _};
use gpui_kit::*;
use rust_i18n::t;
use std::path::{Path, PathBuf};
use sumi_document::{BlockCommand, Command, InlineFormat, TableCommand};
use sumi_editor::{Editor, EditorEvent, Mode};
use sumi_persist::{PersistError, Session};

/// One application window.
pub struct SumiWindow {
    editor: Entity<Editor>,
    menu_bar: Option<Entity<AppMenuBar>>,
    status_bar: Entity<StatusBar>,
    spelling: Entity<WindowSpelling>,
    word_count: Entity<WordCount>,
    safety: (Entity<DocSafety>, Subscription),
    workspace: Entity<Workspace>,
    sidebar: Entity<Sidebar>,
    show_sidebar: bool,
    sidebar_width: f32,
    quick_open: Option<(Entity<QuickOpen>, Subscription)>,
    /// Save-failure banner text (`docs/design/interface.md#dialogs-empty-states`).
    save_error: Option<String>,
    /// Text last exchanged with other windows showing the same file.
    sync_text: String,
    /// Pending full-text compensation.
    full_sync: Option<Task<()>>,
    /// Range to select once the window shows this file (search result).
    reveal_after_switch: Option<(PathBuf, std::ops::Range<usize>)>,
    find_bar: Option<(Entity<FindBar>, Subscription)>,
    export: Entity<ExportPanel>,
    show_status_bar: bool,
    /// Read-Only / Focus / Typewriter Mode and the zoom indicator.
    display: Entity<DisplayModes>,
    edit_tools: Entity<EditTools>,
    /// The state the menus were last built from.
    menu_state: MenuState,
    _subscriptions: Vec<Subscription>,
}

impl SumiWindow {
    /// Creates the view for a document session.
    pub fn new(session: Session, window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let width = f32::from(window.viewport_size().width);
        let style = crate::theme::window_style(width, cx);
        let render = crate::settings::render_settings(&AppState::get(cx).prefs);
        let editor = cx.new(|cx| {
            let mut e = Editor::new(DocSession(session), style, cx);
            e.set_render_settings(render, cx);
            e
        });
        let word_count = cx.new(|cx| WordCount::new(editor.clone(), cx));
        let spelling = cx.new(|cx| WindowSpelling::new(&editor, cx));
        let status_bar =
            cx.new(|cx| StatusBar::new(editor.clone(), word_count.clone(), spelling.clone(), cx));
        let menu_bar = (!cfg!(target_os = "macos")).then(|| AppMenuBar::new(cx));
        let safety = Self::new_safety(&editor, window, cx);
        let workspace = cx.new(|_| Workspace::new());
        let sidebar = cx.new(|cx| Sidebar::new(editor.clone(), workspace.clone(), window, cx));
        let display = cx.new(|_| DisplayModes::new(editor.clone()));
        let edit_tools = cx.new(|cx| EditTools::new(editor.clone(), cx));
        let sidebar_width = if width <= 1000. {
            NARROW_WIDTH
        } else {
            DEFAULT_WIDTH
        };
        let export = cx.new(|_| ExportPanel::new());
        let mut subs = vec![
            cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
                this.on_editor_event(ev, window, cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| this.refresh_style(window, cx)),
            // The separate dark theme follows the system appearance live.
            cx.observe_window_appearance(window, |_, window, cx| {
                let dark = crate::bootstrap::is_dark(window.appearance());
                cx.defer(move |cx| crate::bootstrap::system_appearance_changed(dark, cx));
            }),
            // View menu check marks follow the active window.
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    cx.defer(crate::bootstrap::refresh_menus);
                }
            }),
            cx.subscribe_in(
                &sidebar,
                window,
                |this, _, ev: &SidebarEvent, window, cx| match ev {
                    SidebarEvent::Open(path) => this.switch_to(path.clone(), window, cx),
                    SidebarEvent::OpenInNewWindow(path) => {
                        let path = path.clone();
                        cx.defer(move |cx| crate::bootstrap::open_in_new_window(&path, cx));
                    }
                    SidebarEvent::Renamed(from, to) => {
                        // Open documents follow a rename of themselves or
                        // of a folder above them.
                        let (from, to) = (from.clone(), to.clone());
                        cx.defer(move |cx| path_moved(&from, &to, cx));
                    }
                    SidebarEvent::OpenAt(path, range) => {
                        this.reveal_after_switch = Some((path.clone(), range.clone()));
                        this.switch_to(path.clone(), window, cx);
                    }
                    SidebarEvent::JumpTo(at) => {
                        let at = *at;
                        this.editor.update(cx, |e, cx| {
                            e.select(sumi_document::Selection::caret(at), cx);
                        });
                        this.focus_editor(window, cx);
                    }
                },
            ),
        ];
        subs.push(cx.observe(&export, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&spelling, |_, _, cx| cx.notify()));
        let mut this = Self {
            editor,
            menu_bar,
            status_bar,
            spelling,
            word_count,
            safety,
            workspace,
            sidebar,
            show_sidebar: false,
            sidebar_width,
            quick_open: None,
            reveal_after_switch: None,
            save_error: None,
            sync_text: String::new(),
            full_sync: None,
            find_bar: None,
            export,
            display,
            edit_tools,
            menu_state: MenuState::default(),
            show_status_bar: AppState::get(cx).prefs.appearance.show_status_bar,
            _subscriptions: subs,
        };
        this.update_title(window, cx);
        this.sync_text = this.editor.read(cx).document().text().to_owned();
        this
    }

    #[cfg(test)]
    pub(crate) fn editor_text(&self, cx: &App) -> String {
        self.editor.read(cx).document().text().to_owned()
    }

    #[cfg(test)]
    pub(crate) fn save_error_for_test(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn is_dirty_for_test(&self, cx: &App) -> bool {
        self.editor.read(cx).document().is_dirty()
    }

    /// Inserts text at the end as a typing edit (tests).
    #[cfg(test)]
    pub(crate) fn type_for_test(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |e, cx| {
            let doc = e.document();
            let at = doc.text().trim_end_matches('\n').chars().count();
            let req = sumi_document::EditRequest {
                base_revision: doc.revision(),
                edits: vec![sumi_document::TextEdit::insert(at, text)],
                selection_after: sumi_document::Selection::caret(at + text.chars().count()),
                origin: sumi_document::Origin::Typing,
                merge: None,
                replaces_document: false,
            };
            e.apply(req, cx).unwrap();
        });
    }

    #[cfg(test)]
    pub(crate) fn save_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        self.write(None, window, cx)
    }

    /// Whether the document has unsaved changes.
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).document().is_dirty()
    }

    /// Read-Only / Focus / Typewriter / Source Code Mode of this window.
    pub fn session_state(&self, cx: &App) -> sumi_config::SessionState {
        let prefs = &AppState::get(cx).prefs;
        sumi_config::SessionState {
            has_file: self.path(cx).is_some(),
            status_bar: self.show_status_bar,
            word_count: self.word_count.read(cx).is_open(),
            toolbar: prefs.appearance.show_toolbar,
            inspector: cfg!(debug_assertions) && prefs.general.debug,
            ..self.display.read(cx).session(cx)
        }
    }

    /// The workspace folder.
    pub fn folder(&self, cx: &App) -> Option<PathBuf> {
        self.workspace.read(cx).root().map(Path::to_path_buf)
    }

    /// Lists the workspace folder again (its filter preferences changed).
    pub fn refresh_workspace(&self, cx: &mut App) {
        self.workspace.update(cx, |w, cx| w.refresh(cx));
    }

    /// Applies the display-mode preferences to the editor.
    pub fn refresh_display_modes(&self, cx: &mut App) {
        self.display.update(cx, |d, cx| d.apply(cx));
    }

    /// Everything the menus of this window depend on.
    pub fn menu_state(&self, cx: &App) -> MenuState {
        self.edit_tools
            .read(cx)
            .menu_state(self.session_state(cx), cx)
    }

    #[cfg(test)]
    pub(crate) fn display_for_test(&self) -> Entity<DisplayModes> {
        self.display.clone()
    }

    #[cfg(test)]
    pub(crate) fn spelling_for_test(&self) -> Entity<WindowSpelling> {
        self.spelling.clone()
    }

    #[cfg(test)]
    pub(crate) fn edit_tools_for_test(&self) -> Entity<EditTools> {
        self.edit_tools.clone()
    }

    #[cfg(test)]
    pub(crate) fn editor_for_test(&self) -> Entity<Editor> {
        self.editor.clone()
    }

    #[cfg(test)]
    pub(crate) fn word_count_for_test(&self) -> Entity<WordCount> {
        self.word_count.clone()
    }

    #[cfg(test)]
    pub(crate) fn sidebar_for_test(&self) -> Entity<Sidebar> {
        self.sidebar.clone()
    }

    #[cfg(test)]
    pub(crate) fn tree_names_for_test(&self, cx: &App) -> Vec<String> {
        let rows = self.workspace.read(cx).rows();
        rows.iter().map(|r| r.name.clone()).collect()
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
        if let Some(old) = self.path(cx)
            && session.document().path() != Some(&old)
        {
            cx.global_mut::<AppState>().closed_files.push(&old);
        }
        let width = f32::from(window.viewport_size().width);
        let style = crate::theme::window_style(width, cx);
        let render = crate::settings::render_settings(&AppState::get(cx).prefs);
        let editor = cx.new(|cx| {
            let mut e = Editor::new(DocSession(session), style, cx);
            e.set_render_settings(render, cx);
            e
        });
        self._subscriptions[0] =
            cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
                this.on_editor_event(ev, window, cx);
            });
        self.status_bar
            .update(cx, |s, cx| s.set_editor(editor.clone(), cx));
        self.spelling.update(cx, |s, cx| s.set_editor(&editor, cx));
        self.word_count
            .update(cx, |w, cx| w.set_editor(editor.clone(), cx));
        self.safety = Self::new_safety(&editor, window, cx);
        self.sidebar
            .update(cx, |s, cx| s.set_editor(editor.clone(), cx));
        self.display
            .update(cx, |d, cx| d.set_editor(editor.clone(), cx));
        self.edit_tools
            .update(cx, |t, cx| t.set_editor(editor.clone(), cx));
        self.find_bar = None;
        self.editor = editor;
        self.update_title(window, cx);
        self.sync_text = self.editor.read(cx).document().text().to_owned();
        self.full_sync = None;
        self.focus_editor(window, cx);
        self.apply_reveal(cx);
        cx.notify();
    }

    fn apply_reveal(&mut self, cx: &mut Context<'_, Self>) {
        let Some((path, range)) = self.reveal_after_switch.take() else {
            return;
        };
        if self.path(cx).as_deref() == Some(path.as_path()) {
            self.editor.update(cx, |e, cx| {
                e.select(sumi_document::Selection::range(range.start, range.end), cx);
            });
        }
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
                    this.save_error = Some(format!("{msg} {detail}"));
                    cx.notify();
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
        let style = crate::theme::window_style(width, cx);
        self.editor.update(cx, |e, cx| e.set_style(style, cx));
    }

    /// Applies changed Preferences to this window: the editing settings of
    /// the document and, when `status_bar` is set, the status bar visibility.
    pub fn apply_preferences(
        &mut self,
        status_bar: Option<bool>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let settings = crate::settings::edit_settings(&AppState::get(cx).prefs);
        self.editor
            .update(cx, |e, _| e.document_mut().set_settings(settings));
        self.edit_tools.update(cx, |t, cx| t.apply_preferences(cx));
        if let Some(show) = status_bar {
            self.show_status_bar = show;
        }
        self.refresh_style(window, cx);
        cx.notify();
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
                self.send_edit(cx);
                cx.notify();
            }
            EditorEvent::SelectionChanged | EditorEvent::Hint(_) => {}
        }
        // Enabling conditions and check marks follow the caret.
        let state = self.menu_state(cx);
        if state != self.menu_state {
            self.menu_state = state;
            cx.defer(crate::bootstrap::refresh_menus);
        }
    }

    fn render_save_banner(&self, message: String, cx: &mut Context<'_, Self>) -> impl IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
        h_flex()
            .id("save-failure-banner")
            .flex_none()
            .w_full()
            .px_3()
            .py_1()
            .gap_2()
            .text_sm()
            .bg(cx.theme().danger.opacity(0.12))
            .border_b_1()
            .border_color(cx.theme().danger)
            .child(div().flex_1().child(message))
            .child(
                Button::new("save-retry")
                    .xsmall()
                    .label(t!("banner.retry").to_string())
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(Run("file.save")), cx);
                    }),
            )
            .child(
                Button::new("save-save-as")
                    .xsmall()
                    .label(t!("cmd.file.save_as").to_string())
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(Run("file.save_as")), cx);
                    }),
            )
            .child(
                Button::new("save-dismiss")
                    .ghost()
                    .xsmall()
                    .label("×")
                    .tooltip(t!("banner.dismiss").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_error = None;
                        cx.notify();
                    })),
            )
    }

    // ----- same-document synchronization ------------------------------------

    /// Sends this window's latest edit to the windows showing the same file
    /// and schedules the full-text compensation. Replayed edits leave the
    /// text equal to `sync_text`, so they are never sent back.
    fn send_edit(&mut self, cx: &mut Context<'_, Self>) {
        let text = self.editor.read(cx).document().text().to_owned();
        if text == self.sync_text {
            return;
        }
        let Some(path) = self.path(cx) else {
            self.sync_text = text;
            return;
        };
        let (start, old_end, replacement) = sumi_document::minimal_diff(&self.sync_text, &text);
        let edit = sumi_document::TextEdit::new(start..old_end, replacement);
        self.sync_text = text;
        let peers = crate::shell::sync::peers(&path, cx.entity_id(), cx);
        if peers.is_empty() {
            return;
        }
        for (handle, view) in peers {
            let edit = edit.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, _, cx| {
                    view.update(cx, |v, cx| v.receive_edit(edit, cx));
                });
            });
        }
        self.full_sync = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::shell::sync::FULL_SYNC_DELAY)
                .await;
            this.update(cx, |this, cx| this.send_full_text(cx)).ok();
        }));
    }

    fn send_full_text(&mut self, cx: &mut Context<'_, Self>) {
        let Some(path) = self.path(cx) else {
            return;
        };
        let text = self.editor.read(cx).document().text().to_owned();
        for (handle, view) in crate::shell::sync::peers(&path, cx.entity_id(), cx) {
            let text = text.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, _, cx| {
                    view.update(cx, |v, cx| v.receive_full_text(&text, cx));
                });
            });
        }
    }

    /// Replays a peer's edit through this window's undo stack. An edit that
    /// does not apply (this window diverged) is dropped; the full-text
    /// message that follows restores consistency.
    pub fn receive_edit(&mut self, edit: sumi_document::TextEdit, cx: &mut Context<'_, Self>) {
        if self.editor.read(cx).document().text() != self.sync_text {
            return;
        }
        self.apply_sync(vec![edit], cx);
    }

    /// Full-text compensation: adopt the peer's text when it differs.
    pub fn receive_full_text(&mut self, text: &str, cx: &mut Context<'_, Self>) {
        let current = self.editor.read(cx).document().text().to_owned();
        if current == text {
            self.sync_text = current;
            return;
        }
        let (start, old_end, replacement) = sumi_document::minimal_diff(&current, text);
        self.apply_sync(
            vec![sumi_document::TextEdit::new(start..old_end, replacement)],
            cx,
        );
    }

    fn apply_sync(&mut self, edits: Vec<sumi_document::TextEdit>, cx: &mut Context<'_, Self>) {
        self.safety.0.update(cx, |s, _| s.ignore_next_change());
        let applied = self.editor.update(cx, |e, cx| {
            let doc = e.document();
            let req = sumi_document::EditRequest {
                base_revision: doc.revision(),
                selection_after: doc.selection().mapped(&edits),
                edits,
                origin: sumi_document::Origin::WindowSync,
                merge: None,
                replaces_document: false,
            };
            e.apply(req, cx).is_ok()
        });
        // Keep the selection and scroll of this window; the text is now the
        // shared one, so the resulting Edited event sends nothing back.
        self.sync_text = self.editor.read(cx).document().text().to_owned();
        if !applied {
            self.safety.0.update(cx, |s, _| s.clear_ignored_change());
        }
    }

    /// A peer saved the shared file: adopt its disk state without writing.
    pub fn adopt_save(
        &mut self,
        baseline: sumi_persist::DiskBaseline,
        text: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.with_session(cx, |s| s.adopt_save(baseline, text));
        self.safety.0.update(cx, |s, cx| s.saved(cx));
        self.update_title(window, cx);
        cx.notify();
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
        if self.display.update(cx, |d, cx| d.run(id, cx)) || self.run_file_command(id, window, cx) {
            return;
        }
        if self.edit_tools.update(cx, |t, cx| t.run(id, window, cx)) {
            return;
        }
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
            "edit.find" | "edit.replace" => self.open_find(id == "edit.replace", window, cx),
            "edit.find_next" | "edit.find_previous" => match &self.find_bar {
                Some((bar, _)) => {
                    bar.update(cx, |b, cx| b.step(id == "edit.find_next", window, cx));
                }
                None => self.open_find(false, window, cx),
            },
            "edit.spell_check" => {
                self.spelling.update(cx, |s, cx| s.toggle_panel(window, cx));
            }
            "view.status_bar" => {
                self.show_status_bar = !self.show_status_bar;
                cx.defer(crate::bootstrap::refresh_menus);
                cx.notify();
            }
            "view.word_count" => {
                self.word_count.update(cx, |w, cx| w.toggle(cx));
                cx.defer(crate::bootstrap::refresh_menus);
                cx.notify();
            }
            // The toolbar is one application-wide preference.
            "view.toolbar" => cx.defer(|cx| {
                crate::features::preferences::update(cx, |p| {
                    p.appearance.show_toolbar = !p.appearance.show_toolbar;
                });
            }),
            // A19: the GPUI inspector, in builds that have it.
            #[cfg(debug_assertions)]
            "view.dev_tools" if AppState::get(cx).prefs.general.debug => {
                window.toggle_inspector(cx);
            }
            "view.fullscreen" => window.toggle_fullscreen(),
            "view.switch_documents" => {
                // Cycles through the windows (Primary+Tab).
                let me = window.window_handle();
                let windows: Vec<_> = AppState::get(cx).windows.iter().map(|(h, _)| *h).collect();
                if let Some(ix) = windows.iter().position(|h| *h == me) {
                    let next = windows[(ix + 1) % windows.len()];
                    if next != me {
                        cx.defer(move |cx| {
                            let _ = next.update(cx, |_, window, _| window.activate_window());
                        });
                    }
                }
            }
            "view.toggle_sidebar" => {
                self.show_sidebar = !self.show_sidebar;
                cx.notify();
            }
            "view.search" => {
                self.show_sidebar = true;
                self.sidebar.update(cx, |s, cx| s.show_search(window, cx));
                cx.notify();
            }
            "view.outline" => {
                self.show_sidebar = true;
                self.sidebar
                    .update(cx, |s, cx| s.set_tab(SidebarTab::Outline, cx));
                cx.notify();
            }
            "view.file_tree" | "view.articles" => {
                let view = if id == "view.articles" {
                    FilesView::List
                } else {
                    FilesView::Tree
                };
                self.show_sidebar = true;
                self.sidebar.update(cx, |s, cx| s.set_files_view(view, cx));
                cx.notify();
            }
            id if crate::features::export::handles(id) => {
                let (editor, export) = (self.editor.clone(), self.export.clone());
                self.after_composition(window, cx, move |_, w, c| {
                    export.update(c, |e, c| e.run_command(id, &editor, w, c));
                });
            }
            "file.open_folder" => self.prompt_open_folder(window, cx),
            "file.quick_open" => self.open_quick_open(window, cx),
            help if help.starts_with("help.") => crate::features::help::run(help, window, cx),
            "file.preferences" => cx.defer(crate::features::preferences::open),
            "file.export_settings" => cx.defer(crate::features::preferences::open_export),
            "file.properties" => {
                crate::features::file_settings::open(self.editor.clone(), window, cx);
            }
            _ => {}
        }
    }

    /// Opens (or focuses) the find bar; `replace` adds the replace row
    /// (`docs/design/workspace.md#document-find`).
    fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.find_bar.is_none() {
            let editor = self.editor.clone();
            let bar = cx.new(|cx| FindBar::new(editor, replace, window, cx));
            let sub = cx.subscribe(&bar, |this, _, ev: &FindBarEvent, cx| match ev {
                FindBarEvent::Closed => {
                    this.find_bar = None;
                    cx.notify();
                }
            });
            self.find_bar = Some((bar, sub));
        }
        if let Some((bar, _)) = &self.find_bar {
            bar.update(cx, |b, cx| b.show(replace, window, cx));
        }
        cx.notify();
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

    fn on_spelling(
        &mut self,
        action: &SpellingAction,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        crate::features::spelling::menu::run(action, &self.editor, window, cx);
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

    fn on_export_with(
        &mut self,
        ExportWith(id): &ExportWith,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let request = ExportRequest::Profile(id.to_string());
        let (editor, export) = (self.editor.clone(), self.export.clone());
        self.after_composition(window, cx, move |_, w, c| {
            export.update(c, |e, c| e.export(request, &editor, w, c));
        });
    }

    fn on_set_theme(
        &mut self,
        SetTheme(id): &SetTheme,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let id = id.clone();
        cx.defer(move |cx| crate::bootstrap::set_theme(&id, cx));
    }

    /// Opens `dir` as this window's workspace and shows the Files page.
    pub fn open_folder(&mut self, dir: PathBuf, cx: &mut Context<'_, Self>) {
        cx.update_global::<AppState, _>(|s, _| {
            if s.recent
                .record(sumi_workspace::RecentKind::Folder, &dir)
                .unwrap_or(false)
            {
                s.save_recent();
            }
        });
        self.workspace.update(cx, |w, cx| w.open(dir, cx));
        if let Some(path) = self.path(cx) {
            self.workspace.update(cx, |w, cx| w.reveal(&path, cx));
        }
        self.show_sidebar = true;
        self.sidebar
            .update(cx, |s, cx| s.set_tab(SidebarTab::Files, cx));
        cx.notify();
    }

    fn prompt_open_folder(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(dir) = paths.pop()
            {
                this.update(cx, |this, cx| this.open_folder(dir, cx)).ok();
            }
        })
        .detach();
    }

    /// Quick Open over the workspace documents and recent files.
    fn open_quick_open(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let ws = self.workspace.read(cx);
        let root = ws.root().map(Path::to_path_buf);
        let documents = ws.documents();
        let recent = cx.update_global::<AppState, _>(|s, _| s.recent_files());
        let panel = cx.new(|cx| QuickOpen::new(root, documents, recent, window, cx));
        let sub = cx.subscribe_in(
            &panel,
            window,
            |this, _, ev: &QuickOpenEvent, window, cx| {
                this.quick_open = None;
                match ev {
                    QuickOpenEvent::Open(path) => this.switch_to(path.clone(), window, cx),
                    QuickOpenEvent::Dismiss => this.focus_editor(window, cx),
                }
                cx.notify();
            },
        );
        panel.update(cx, |p, cx| p.focus(window, cx));
        self.quick_open = Some((panel, sub));
        cx.notify();
    }

    /// Shows another file in this window (sidebar, Quick Open): unsaved
    /// changes are saved without asking when "save when switching" applies
    /// (forced on with autosave), otherwise the user is asked first
    /// (`docs/design/workspace.md#autosave`).
    pub fn switch_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<'_, Self>) {
        // A non-Markdown file opens in a preview window; this document stays.
        if crate::features::file_preview::is_preview_path(&path, cx) {
            cx.defer(move |cx| crate::bootstrap::open_path(&path, None, cx));
            return;
        }
        if self.path(cx).as_deref() == Some(path.as_path()) {
            self.apply_reveal(cx);
            self.focus_editor(window, cx);
            return;
        }
        self.editor.update(cx, |e, cx| e.commit_surface(cx));
        let handle = window.window_handle();
        let open = move |cx: &mut App| crate::bootstrap::open_in_window(&path, handle, cx);
        if !self.editor.read(cx).document().is_dirty() || self.is_pristine(cx) {
            self.settle_draft(cx);
            cx.defer(open);
            return;
        }
        let save_silently = sumi_persist::save_on_switch(&AppState::get(cx).prefs);
        if save_silently && self.path(cx).is_some() {
            if self.write(None, window, cx) {
                self.settle_draft(cx);
                cx.defer(open);
            }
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
        cx.spawn_in(window, async move |this, cx| {
            let choice = answer.await;
            this.update_in(cx, |this, window, cx| match choice {
                Ok(0) if this.path(cx).is_some() => {
                    if this.write(None, window, cx) {
                        this.settle_draft(cx);
                        cx.defer(open);
                    }
                }
                Ok(0) => this.save(true, window, cx),
                Ok(1) => {
                    this.settle_draft(cx);
                    cx.defer(open);
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn settle_draft(&mut self, cx: &mut Context<'_, Self>) {
        let state = AppState::get(cx);
        if let Some(drafts) = state.drafts.clone() {
            let meta = state.draft_meta();
            self.with_session(cx, |s| sumi_persist::settle_draft(&drafts, s, &meta));
        }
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
            let asked = self.ask_save_path(cx);
            cx.spawn_in(window, async move |this, cx| {
                if let Some(path) = asked.await {
                    this.update_in(cx, |this, window, cx| this.write(Some(path), window, cx))
                        .ok();
                }
            })
            .detach();
        } else {
            self.write(None, window, cx);
        }
    }

    /// Shows the save dialog, suggesting the document's folder and name.
    fn ask_save_path(&self, cx: &mut Context<'_, Self>) -> Task<Option<PathBuf>> {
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
        cx.spawn(async move |_, _| rx.await.ok()?.ok()?)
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
                self.save_error = None;
                self.safety.0.update(cx, |s, cx| s.saved(cx));
                // Windows showing the same file adopt this save (no second
                // write).
                if let Some(path) = self.path(cx) {
                    let text = self.editor.read(cx).document().text().to_owned();
                    let baseline = self.with_session(cx, |s| s.baseline().cloned()).flatten();
                    if let Some(baseline) = baseline {
                        for (handle, view) in crate::shell::sync::peers(&path, cx.entity_id(), cx) {
                            let (baseline, text) = (baseline.clone(), text.clone());
                            cx.defer(move |cx| {
                                let _ = handle.update(cx, |_, window, cx| {
                                    view.update(cx, |v, cx| {
                                        v.adopt_save(baseline, &text, window, cx)
                                    });
                                });
                            });
                        }
                    }
                }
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
            Err(PersistError::ReadOnly { .. }) => {
                // File-system permission: suggest Save As
                // (`docs/design/interface.md#read-only-mode`).
                let msg = t!("error.save_read_only", name = self.display_name(cx)).to_string();
                let save_as = t!("dialog.save_as").to_string();
                let cancel = t!("dialog.cancel").to_string();
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &msg,
                    None,
                    &[save_as.as_str(), cancel.as_str()],
                    cx,
                );
                cx.spawn_in(window, async move |this, cx| {
                    if matches!(answer.await, Ok(0)) {
                        this.update_in(cx, |this, window, cx| this.save(true, window, cx))
                            .ok();
                    }
                })
                .detach();
                false
            }
            Err(err) => {
                // A banner above the body with Retry and Save As; dismissing
                // it does not clear the unsaved marker.
                let name = self.display_name(cx);
                let msg = t!("error.save_failed", name = name).to_string();
                self.save_error = Some(format!("{msg} {err} ({})", err.code()));
                let _ = window;
                cx.notify();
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
        self.settle_draft(cx);
        let (file, folder) = (self.path(cx), self.folder(cx));
        let me = window.window_handle();
        let last = cx.update_global::<AppState, _>(|s, _| {
            if let Some(path) = &file {
                s.closed_files.push(path);
            }
            s.windows.retain(|(h, v)| *h != me && v.upgrade().is_some());
            s.windows.is_empty()
        });
        crate::features::startup::window_closing(file, folder, last, cx);
        window.remove_window();
    }
}

/// Document commands reachable from menus and shortcuts.
fn document_command(id: &str) -> Option<Command> {
    use BlockCommand as B;
    use TableCommand as T;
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
        "format.inline_math" => Command::ToggleFormat(InlineFormat::Math),
        "format.comment" => Command::ToggleFormat(InlineFormat::Comment),
        "format.link" => Command::Link,
        "format.insert_image" => Command::Image,
        "table.row_above" => Command::Table(T::InsertRowAbove),
        // Primary+Enter: outside a table it starts a paragraph below.
        "table.row_below" => Command::PrimaryEnter,
        "table.column_left" => Command::Table(T::InsertColumnLeft),
        "table.column_right" => Command::Table(T::InsertColumnRight),
        "table.move_row_up" => Command::Table(T::MoveRowUp),
        "table.move_row_down" => Command::Table(T::MoveRowDown),
        "table.move_column_left" => Command::Table(T::MoveColumnLeft),
        "table.move_column_right" => Command::Table(T::MoveColumnRight),
        "table.delete_row" => Command::Table(T::DeleteRow),
        "table.delete_column" => Command::Table(T::DeleteColumn),
        "table.prettify" => Command::Table(T::Prettify),
        "table.delete" => Command::Table(T::DeleteTable),
        "format.clear" => Command::ClearFormat,
        _ => return None,
    })
}

impl Render for SumiWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = AppState::get(cx).theme.clone();
        let bg = crate::theme::hsla(theme.colors.background);
        let fg = crate::theme::hsla(theme.colors.foreground);
        let mut root = div()
            .id("sumi-window")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(bg)
            .text_color(fg)
            .on_action(cx.listener(Self::on_run))
            .on_action(cx.listener(Self::on_open_recent))
            .on_action(cx.listener(Self::on_set_theme))
            .on_action(cx.listener(Self::on_export_with))
            .on_action(cx.listener(Self::on_spelling))
            .on_drop(cx.listener(Self::on_drop_paths))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                this.display.update(cx, |d, cx| d.on_wheel(ev, cx));
            }));
        if let Some(bar) = &self.menu_bar {
            // The drawn menu bar (A9) fills its parent, so it gets a fixed row.
            root = root.child(
                div()
                    .flex_none()
                    .w_full()
                    .h(crate::theme::ui_px(30.))
                    .child(bar.clone()),
            );
        }
        // Sidebar on the left; content viewport and status bar on the right
        // (`docs/design/interface.md#region-composition`). The sidebar never
        // becomes an overlay and is hidden in Source Code Mode and when the
        // window is 500 px wide or less.
        let narrow = f32::from(window.viewport_size().width) <= 500.;
        let source = self.editor.read(cx).mode() == Mode::Source;
        let mut columns = div().flex().flex_row().flex_1().min_h_0();
        if self.show_sidebar && !narrow && !source {
            columns = columns.child(
                div()
                    .flex_none()
                    .h_full()
                    .w(crate::theme::ui_px(self.sidebar_width))
                    .border_r_1()
                    .border_color(crate::theme::hsla(theme.colors.border))
                    .child(self.sidebar.clone()),
            );
        }
        let mut right = div().flex().flex_col().flex_1().min_w_0().h_full();
        if let Some(message) = self.save_error.clone() {
            right = right.child(self.render_save_banner(message, cx));
        }
        // The find bar overlays the top edge of the content viewport.
        let mut content = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child({
                let (tools, display) = (self.edit_tools.clone(), self.display.clone());
                div()
                    .id("editing-area")
                    .size_full()
                    .child(self.editor.clone())
                    .context_menu(move |menu, window, cx| {
                        // Spelling comes first; the rest depends on the caret.
                        let editor = tools.read(cx).editor().clone();
                        let (tools, display) = (tools.clone(), display.clone());
                        spelling::popup(menu, &editor, window, cx, move |menu, window, cx| {
                            context_menu::build(&tools, &display, menu, window, cx)
                        })
                    })
            })
            .child(self.display.clone())
            .child(self.edit_tools.clone());
        // The word-count popover and the toolbar float at the bottom; both
        // are hidden in Source Code Mode.
        if !source {
            let toolbar = AppState::get(cx).prefs.appearance.show_toolbar;
            if toolbar {
                let zoom = AppState::get(cx).prefs.appearance.zoom;
                let mut width = f32::from(window.viewport_size().width) / zoom;
                if self.show_sidebar && !narrow {
                    width -= self.sidebar_width;
                }
                content = content.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(crate::theme::ui_px(12.))
                        .flex()
                        .justify_center()
                        .child(crate::features::toolbar::render(&self.editor, width, cx)),
                );
            }
            // Above the toolbar when both are open.
            content = content.child(
                div()
                    .absolute()
                    .right(crate::theme::ui_px(16.))
                    .bottom(crate::theme::ui_px(if toolbar { 64. } else { 8. }))
                    .child(self.word_count.clone()),
            );
        }
        // Export / print / import notifications: a banner at the top of the
        // content viewport, hidden while the find bar is open.
        if self.find_bar.is_none() && self.export.read(cx).is_visible() {
            content = content.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(self.export.clone()),
            );
        }
        if let Some((bar, _)) = &self.find_bar {
            content = content.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .child(bar.clone()),
            );
        }
        right = right.child(content);
        if self.show_status_bar {
            right = right.child(div().flex_none().w_full().child(self.status_bar.clone()));
        }
        root = root.child(columns.child(right));
        let anchored = self.show_status_bar && !source;
        root = root.children(
            self.spelling
                .update(cx, |s, cx| s.overlay(anchored, window, cx)),
        );
        // Quick Open: centered in the window at the top of the content
        // viewport; toggling the sidebar does not move it.
        if let Some((panel, _)) = &self.quick_open {
            let top = if self.menu_bar.is_some() { 30. } else { 0. };
            root = root.child(
                div()
                    .absolute()
                    .top(crate::theme::ui_px(top + 8.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(panel.clone()),
            );
        }
        root
    }
}
