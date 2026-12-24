//! Sidebar (`docs/design/interface.md#sidebar`,
//! `docs/design/interface.md#file-tree-file-list`): the Files page (file
//! tree of the workspace folder, or an "Open Folder" entry) and the Outline
//! page (headings of the current document, indented by level).

use crate::commands::Run;
use crate::features::workspace::{ListItem, Workspace, WorkspaceChanged};
use crate::features::workspace_search::{OpenMatch, WorkspaceSearch};
use crate::shell::state::AppState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use sumi_document::outline::{HeadingEntry, OutlineRow, heading_index, outline_rows, outline_tree};
use sumi_editor::{Editor, EditorEvent};
use sumi_syntax::NodeId;
use sumi_workspace::{EntryKind, FileOperation, TreeRow};

/// Default width, and the narrow default for windows up to 1000 px wide.
pub const DEFAULT_WIDTH: f32 = 270.;
/// Narrow default width.
pub const NARROW_WIDTH: f32 = 240.;

/// Sidebar page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    /// File tree.
    Files,
    /// Document outline.
    Outline,
    /// Workspace content search (the tabs become "Files (back)" and
    /// "Search").
    Search,
}

/// How the Files page shows the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesView {
    /// File tree.
    Tree,
    /// Flat file list with excerpts (articles view).
    List,
}

/// What the window does for the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarEvent {
    /// Open a file from the tree.
    Open(PathBuf),
    /// Move the caret to a document offset (outline entry).
    JumpTo(usize),
    /// Open a file and select a range (search result).
    OpenAt(PathBuf, std::ops::Range<usize>),
    /// Open a file in a new window.
    OpenInNewWindow(PathBuf),
    /// A file or folder was renamed (the open document may follow it).
    Renamed(PathBuf, PathBuf),
}

/// File tree context-menu commands
/// (`docs/design/workspace.md#create-rename-copy-move-delete`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileAction {
    Open,
    OpenInNewWindow,
    Undo,
    NewFile,
    NewFolder,
    Search,
    Rename,
    Duplicate,
    Delete,
    Properties,
    CopyPath,
    OpenLocation,
    ExpandAll,
    CollapseAll,
}

/// Inline rename state: errors are shown inside the input box.
struct Renaming {
    path: PathBuf,
    input: Entity<InputState>,
    error: Option<String>,
    _subscription: Subscription,
}

/// Sidebar state.
pub struct Sidebar {
    editor: Entity<Editor>,
    workspace: Entity<Workspace>,
    tab: SidebarTab,
    rows: Rc<Vec<TreeRow>>,
    outline: Rc<Vec<HeadingEntry>>,
    /// Headings whose sub-headings are hidden in the collapsible outline.
    collapsed: HashSet<NodeId>,
    /// File to scroll to once the tree has its row ("Reveal in Sidebar").
    scroll_to: Option<PathBuf>,
    list: UniformListScrollHandle,
    search: Entity<WorkspaceSearch>,
    renaming: Option<Renaming>,
    files_view: FilesView,
    items: Rc<Vec<ListItem>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SidebarEvent> for Sidebar {}

impl Sidebar {
    /// Creates the sidebar for a window's editor and workspace.
    pub fn new(
        editor: Entity<Editor>,
        workspace: Entity<Workspace>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let search = cx.new(|cx| WorkspaceSearch::new(window, cx));
        let subs = vec![
            cx.subscribe(&workspace, |this, ws, _: &WorkspaceChanged, cx| {
                this.rows = ws.read(cx).rows();
                this.items = ws.read(cx).items();
                this.scroll_to_pending();
                let root = ws.read(cx).root().map(std::path::Path::to_path_buf);
                this.search.update(cx, |s, cx| s.set_root(root, cx));
                cx.notify();
            }),
            Self::follow(&editor, cx),
            cx.subscribe(&search, |_, _, ev: &OpenMatch, cx| {
                cx.emit(SidebarEvent::OpenAt(ev.path.clone(), ev.range.clone()));
            }),
        ];
        let rows = workspace.read(cx).rows();
        let outline = Rc::new(heading_index(editor.read(cx).document()));
        Self {
            editor,
            workspace,
            tab: SidebarTab::Files,
            rows,
            outline,
            collapsed: HashSet::new(),
            scroll_to: None,
            list: UniformListScrollHandle::new(),
            search,
            renaming: None,
            files_view: FilesView::Tree,
            items: Rc::default(),
            _subscriptions: subs,
        }
    }

    fn follow(editor: &Entity<Editor>, cx: &mut Context<'_, Self>) -> Subscription {
        cx.subscribe(editor, |this, editor, ev: &EditorEvent, cx| {
            if matches!(ev, EditorEvent::Edited | EditorEvent::ModeChanged(_)) {
                this.outline = Rc::new(heading_index(editor.read(cx).document()));
                cx.notify();
            }
        })
    }

    /// Follows a different editor (the window's session was replaced).
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self._subscriptions[1] = Self::follow(&editor, cx);
        self.outline = Rc::new(heading_index(editor.read(cx).document()));
        self.editor = editor;
        cx.notify();
    }

    /// Shows a page.
    pub fn set_tab(&mut self, tab: SidebarTab, cx: &mut Context<'_, Self>) {
        self.tab = tab;
        cx.notify();
    }

    /// Shows the Files page as a tree or as the articles list
    /// (Primary+Shift+3 / Primary+Shift+2).
    pub fn set_files_view(&mut self, view: FilesView, cx: &mut Context<'_, Self>) {
        self.tab = SidebarTab::Files;
        self.files_view = view;
        cx.notify();
    }

    /// Scrolls the file tree to `path`, now or as soon as the scan finds it.
    pub fn scroll_to_path(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        self.scroll_to = Some(path);
        self.scroll_to_pending();
        cx.notify();
    }

    fn scroll_to_pending(&mut self) {
        if let Some(path) = &self.scroll_to
            && let Some(ix) = self.rows.iter().position(|r| r.path == *path)
        {
            self.list.scroll_to_item(ix, ScrollStrategy::Center);
            self.scroll_to = None;
        }
    }

    /// Rows of the outline: every heading, or the tree with its collapsed
    /// headings (`docs/design/workspace.md#outline-view`).
    pub(crate) fn outline_rows(&self, cx: &App) -> Vec<OutlineRow> {
        if AppState::get(cx).prefs.file.collapsible_outline {
            return outline_rows(&outline_tree(&self.outline), &|ix| {
                self.outline
                    .get(ix)
                    .is_some_and(|h| self.collapsed.contains(&h.node))
            });
        }
        let min_level = self.outline.iter().map(|h| h.level).min().unwrap_or(1);
        self.outline
            .iter()
            .enumerate()
            .map(|(heading, h)| OutlineRow {
                heading,
                depth: usize::from(h.level - min_level),
                has_children: false,
                expanded: false,
            })
            .collect()
    }

    /// Shows or hides the sub-headings of an outline entry.
    pub(crate) fn toggle_heading(&mut self, heading: usize, cx: &mut Context<'_, Self>) {
        if let Some(h) = self.outline.get(heading)
            && !self.collapsed.remove(&h.node)
        {
            self.collapsed.insert(h.node);
        }
        cx.notify();
    }

    /// Expand All / Collapse All of the outline.
    pub(crate) fn set_outline_expanded(&mut self, expanded: bool, cx: &mut Context<'_, Self>) {
        self.collapsed = if expanded {
            HashSet::new()
        } else {
            self.outline.iter().map(|h| h.node).collect()
        };
        cx.notify();
    }

    /// Shows the Search page with the query focused (Primary+Shift+F).
    pub fn show_search(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.tab = SidebarTab::Search;
        let input = self.search.read(cx).focus_handle(cx);
        input.focus(window, cx);
        cx.notify();
    }

    fn file_action(
        &mut self,
        action: FileAction,
        path: PathBuf,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // New entries go into the folder row itself, or next to a file.
        let dir = if is_dir {
            path.clone()
        } else {
            path.parent()
                .map_or_else(|| path.clone(), std::path::Path::to_path_buf)
        };
        let result = match action {
            FileAction::Open => {
                cx.emit(SidebarEvent::Open(path));
                Ok(())
            }
            FileAction::OpenInNewWindow => {
                cx.emit(SidebarEvent::OpenInNewWindow(path));
                Ok(())
            }
            FileAction::Undo => self.workspace.update(cx, |w, cx| w.undo(cx)).map(|op| {
                // Open documents follow their files back.
                let back = match op {
                    FileOperation::Renamed { from, to } => vec![(from, to)],
                    FileOperation::Moved { moves } => moves,
                    _ => Vec::new(),
                };
                for (from, to) in back {
                    cx.emit(SidebarEvent::Renamed(to, from));
                }
            }),
            FileAction::NewFile => {
                self.workspace
                    .update(cx, |w, cx| w.new_file(&dir, cx))
                    .map(|created| {
                        cx.emit(SidebarEvent::Open(created.clone()));
                        self.start_rename(created, window, cx);
                    })
            }
            FileAction::NewFolder => self
                .workspace
                .update(cx, |w, cx| w.new_folder(&dir, cx))
                .map(|created| self.start_rename(created, window, cx)),
            FileAction::Search => {
                window.dispatch_action(Box::new(Run("view.search")), cx);
                Ok(())
            }
            FileAction::Rename => {
                self.start_rename(path, window, cx);
                Ok(())
            }
            FileAction::Duplicate => self
                .workspace
                .update(cx, |w, cx| w.duplicate(&path, cx))
                .map(|_| ()),
            FileAction::Delete => self.workspace.update(cx, |w, cx| w.trash(&path, cx)),
            FileAction::Properties => {
                show_properties(&path, window, cx);
                Ok(())
            }
            FileAction::CopyPath => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                Ok(())
            }
            FileAction::OpenLocation => {
                cx.reveal_path(&path);
                Ok(())
            }
            FileAction::ExpandAll | FileAction::CollapseAll => {
                let expand = action == FileAction::ExpandAll;
                self.workspace
                    .update(cx, |w, cx| w.set_all_expanded(expand, cx));
                Ok(())
            }
        };
        if let Err(err) = result {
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
    }

    /// Shows the inline rename input on `path`'s row.
    fn start_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<'_, Self>) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(name.clone(), window, cx);
            // Select the stem so typing replaces the name, not the extension.
            let stem = std::path::Path::new(&name)
                .file_stem()
                .map_or(name.len(), |s| s.len());
            state.set_selected_range(0..stem, cx);
            state
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.commit_rename(window, cx),
                InputEvent::Blur => {
                    this.renaming = None;
                    cx.notify();
                }
                InputEvent::Change => {
                    if let Some(r) = &mut this.renaming {
                        r.error = None;
                    }
                    cx.notify();
                }
                InputEvent::Focus => {}
            },
        );
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.renaming = Some(Renaming {
            path,
            input,
            error: None,
            _subscription: sub,
        });
        cx.notify();
    }

    fn commit_rename(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(r) = &self.renaming else {
            return;
        };
        let from = r.path.clone();
        let name = r.input.read(cx).value().to_string();
        let current = from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name == current {
            self.renaming = None;
            cx.notify();
            return;
        }
        match self
            .workspace
            .update(cx, |w, cx| w.rename(&from, &name, cx))
        {
            Ok(to) => {
                self.renaming = None;
                cx.emit(SidebarEvent::Renamed(from, to));
            }
            Err(err) => {
                if let Some(r) = &mut self.renaming {
                    r.error = Some(err.to_string());
                }
            }
        }
        cx.notify();
    }

    fn render_tabs(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let underline = cx.theme().foreground;
        let tab = move |id: &'static str, label: String, active: bool| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .cursor_pointer()
                .border_color(underline)
                .when(active, |d| d.font_weight(FontWeight::BOLD).border_b_2())
                .child(label)
        };
        if self.tab == SidebarTab::Search {
            return h_flex()
                .justify_center()
                .gap_2()
                .py_1()
                .text_sm()
                .child(
                    tab("sidebar-back", t!("sidebar.files_back").to_string(), false).on_click(
                        cx.listener(|this, _, _, cx| this.set_tab(SidebarTab::Files, cx)),
                    ),
                )
                .child(tab(
                    "sidebar-search",
                    t!("sidebar.search").to_string(),
                    true,
                ));
        }
        h_flex()
            .justify_center()
            .gap_2()
            .py_1()
            .text_sm()
            .child(
                tab(
                    "sidebar-files",
                    t!("sidebar.files").to_string(),
                    self.tab == SidebarTab::Files,
                )
                .on_click(cx.listener(|this, _, _, cx| this.set_tab(SidebarTab::Files, cx))),
            )
            .child(
                tab(
                    "sidebar-outline",
                    t!("sidebar.outline").to_string(),
                    self.tab == SidebarTab::Outline,
                )
                .on_click(cx.listener(|this, _, _, cx| this.set_tab(SidebarTab::Outline, cx))),
            )
    }

    fn render_files(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        if self.workspace.read(cx).root().is_some() && self.files_view == FilesView::List {
            return self.render_list(window, cx);
        }
        if self.workspace.read(cx).root().is_none() {
            return v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    Button::new("sidebar-open-folder")
                        .label(t!("cmd.file.open_folder").to_string())
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(Run("file.open_folder")), cx);
                        }),
                )
                .into_any_element();
        }
        let current = self.editor.read(cx).document().path().cloned();
        let rows = self.rows.clone();
        let renaming = self
            .renaming
            .as_ref()
            .map(|r| (r.path.clone(), r.input.clone(), r.error.clone()));
        let can_undo = self.workspace.read(cx).can_undo();
        let weak = cx.entity().downgrade();
        let danger = cx.theme().danger;
        let selected_bg = cx.theme().accent;
        let marker = cx.theme().primary;
        let muted = cx.theme().muted_foreground;
        uniform_list(
            "sidebar-tree",
            rows.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|ix| rows.get(ix).cloned().map(|r| (ix, r)))
                    .map(|(ix, row)| {
                        let is_current = current.as_deref() == Some(row.path.as_path());
                        let is_dir = row.kind == EntryKind::Directory;
                        let arrow = match (is_dir, row.has_children, row.expanded) {
                            (true, true, true) => Some(IconName::ChevronDown),
                            (true, true, false) => Some(IconName::ChevronRight),
                            _ => None,
                        };
                        let icon = match (is_dir, row.expanded) {
                            (true, true) => IconName::FolderOpen,
                            (true, false) => IconName::Folder,
                            _ => IconName::File,
                        };
                        let path = row.path.clone();
                        let name: AnyElement = match &renaming {
                            Some((p, input, error)) if *p == row.path => {
                                let mut field = Input::new(input).xsmall();
                                if let Some(e) = error {
                                    field = field.suffix(
                                        div().text_xs().text_color(danger).child(e.clone()),
                                    );
                                }
                                div().flex_1().child(field).into_any_element()
                            }
                            _ => div().truncate().child(row.name).into_any_element(),
                        };
                        let menu_path = row.path.clone();
                        let menu_weak = weak.clone();
                        h_flex()
                            .id(("tree-row", ix))
                            .w_full()
                            .h(crate::theme::ui_px(26.))
                            .pl(crate::theme::ui_px(8. + 14. * row.level as f32))
                            .pr_2()
                            .gap_1()
                            .text_sm()
                            .cursor_pointer()
                            .border_l_2()
                            .border_color(if is_current {
                                marker
                            } else {
                                transparent_black()
                            })
                            .when(is_current, |d| d.bg(selected_bg))
                            .hover(|s| s.bg(selected_bg))
                            .child(
                                div()
                                    .w(crate::theme::ui_px(14.))
                                    .text_color(muted)
                                    .children(arrow.map(|a| Icon::new(a).xsmall())),
                            )
                            .child(Icon::new(icon).small().text_color(muted))
                            .child(name)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if is_dir {
                                    let p = path.clone();
                                    this.workspace.update(cx, |w, cx| w.toggle(&p, cx));
                                } else {
                                    cx.emit(SidebarEvent::Open(path.clone()));
                                }
                            }))
                            .context_menu(move |menu, _, _| {
                                file_menu(
                                    menu,
                                    &menu_weak,
                                    &menu_path,
                                    is_dir,
                                    can_undo,
                                    FilesView::Tree,
                                )
                            })
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .flex_1()
        .into_any_element()
    }

    /// Articles view: name (bold), excerpt (at most two lines), modified
    /// time; more spacing in tall windows
    /// (`docs/design/interface.md#file-tree-file-list`).
    fn render_list(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let items = self.items.clone();
        let current = self.editor.read(cx).document().path().cloned();
        let tall = f32::from(window.viewport_size().height) >= 1000.;
        let row_h = if tall { 104. } else { 92. };
        let selected_bg = cx.theme().accent;
        let muted = cx.theme().muted_foreground;
        let weak = cx.entity().downgrade();
        let can_undo = self.workspace.read(cx).can_undo();
        uniform_list(
            "sidebar-list",
            items.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|ix| items.get(ix).cloned().map(|i| (ix, i)))
                    .map(|(ix, item)| {
                        let is_current = current.as_deref() == Some(item.path.as_path());
                        let modified = item
                            .modified
                            .map(|t| {
                                chrono::DateTime::<chrono::Local>::from(t)
                                    .format("%Y-%m-%d %H:%M")
                                    .to_string()
                            })
                            .unwrap_or_default();
                        let path = item.path.clone();
                        let menu_path = item.path.clone();
                        let menu_weak = weak.clone();
                        v_flex()
                            .id(("list-row", ix))
                            .w_full()
                            .h(crate::theme::ui_px(row_h))
                            .px_3()
                            .py_2()
                            .gap_0p5()
                            .cursor_pointer()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .when(is_current, |d| d.bg(selected_bg))
                            .hover(|s| s.bg(selected_bg))
                            .child(
                                div()
                                    .flex_none()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .truncate()
                                    .child(item.name),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .h(crate::theme::ui_px(36.))
                                    .overflow_hidden()
                                    .text_xs()
                                    .text_color(muted)
                                    .line_clamp(2)
                                    .child(plain_excerpt(
                                        item.excerpt.as_deref().unwrap_or_default(),
                                    )),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(modified),
                            )
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SidebarEvent::Open(path.clone()));
                            }))
                            .context_menu(move |menu, _, _| {
                                file_menu(
                                    menu,
                                    &menu_weak,
                                    &menu_path,
                                    false,
                                    can_undo,
                                    FilesView::List,
                                )
                            })
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.list)
        .flex_1()
        .into_any_element()
    }

    fn render_outline(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        if self.outline.is_empty() {
            return div()
                .flex_1()
                .p_3()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("sidebar.no_headings").to_string())
                .into_any_element();
        }
        let collapsible = AppState::get(cx).prefs.file.collapsible_outline;
        let muted = cx.theme().muted_foreground;
        let weak = cx.entity().downgrade();
        let rows = self.outline_rows(cx);
        v_flex()
            .id("sidebar-outline-list")
            .flex_1()
            .overflow_y_scroll()
            .children(rows.into_iter().filter_map(|row| {
                let h = self.outline.get(row.heading)?;
                let (ix, at) = (row.heading, h.range.start);
                let arrow = row.has_children.then_some(if row.expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                });
                Some(
                    h_flex()
                        .id(("outline-row", ix))
                        .flex_none()
                        .pl(crate::theme::ui_px(12. + 14. * row.depth as f32))
                        .pr_2()
                        .py_1()
                        .gap_1()
                        .text_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().accent))
                        .when(collapsible, |d| {
                            d.child(
                                div()
                                    .id(("outline-arrow", ix))
                                    .flex_none()
                                    .w(crate::theme::ui_px(14.))
                                    .text_color(muted)
                                    .children(arrow.map(|a| Icon::new(a).xsmall()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toggle_heading(ix, cx);
                                    })),
                            )
                        })
                        .child(div().flex_1().min_w_0().truncate().child(h.text.clone()))
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(SidebarEvent::JumpTo(at))),
                        ),
                )
            }))
            .context_menu(move |menu, _, _| outline_menu(menu, &weak, collapsible))
            .into_any_element()
    }

    fn render_bottom_bar(&self, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let name = self
            .workspace
            .read(cx)
            .root()
            .and_then(|r| r.file_name())
            .map_or_else(
                || t!("sidebar.no_folder").to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
        let workspace = self.workspace.downgrade();
        let root = self
            .workspace
            .read(cx)
            .root()
            .map(std::path::Path::to_path_buf);
        let view = self.files_view;
        let right = h_flex()
            .gap_0p5()
            .child(
                Button::new("sidebar-view-toggle")
                    .ghost()
                    .xsmall()
                    .icon(if view == FilesView::Tree {
                        IconName::LayoutDashboard
                    } else {
                        IconName::Folder
                    })
                    .tooltip(if view == FilesView::Tree {
                        t!("cmd.view.articles").to_string()
                    } else {
                        t!("cmd.view.file_tree").to_string()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = if view == FilesView::Tree {
                            FilesView::List
                        } else {
                            FilesView::Tree
                        };
                        this.set_files_view(next, cx);
                    })),
            )
            .when_some(root, |d, root| {
                d.child(
                    Button::new("sidebar-new-file")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Plus)
                        .tooltip(t!("file.menu.new_file").to_string())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.file_action(FileAction::NewFile, root.clone(), true, window, cx);
                        })),
                )
            });
        h_flex()
            .h(crate::theme::ui_px(30.))
            .px_2()
            .justify_between()
            .child(div().w(crate::theme::ui_px(48.)))
            .child(
                Button::new("sidebar-folder")
                    .ghost()
                    .xsmall()
                    .label(name)
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        let ws = workspace.clone();
                        menu.item(
                            PopupMenuItem::new(t!("cmd.file.open_folder").to_string()).on_click(
                                |_, window, cx| {
                                    window.dispatch_action(Box::new(Run("file.open_folder")), cx);
                                },
                            ),
                        )
                        .item(
                            PopupMenuItem::new(t!("sidebar.search").to_string()).on_click(
                                |_, window, cx| {
                                    window.dispatch_action(Box::new(Run("view.search")), cx);
                                },
                            ),
                        )
                        .item(
                            PopupMenuItem::new(t!("sidebar.refresh").to_string()).on_click(
                                move |_, _, cx| {
                                    ws.update(cx, |w, cx| w.refresh(cx)).ok();
                                },
                            ),
                        )
                    }),
            )
            .child(right)
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let body = match self.tab {
            SidebarTab::Files => self.render_files(window, cx),
            SidebarTab::Outline => self.render_outline(cx),
            SidebarTab::Search => div()
                .flex_1()
                .min_h_0()
                .child(self.search.clone())
                .into_any_element(),
        };
        let mut column = v_flex()
            .id("sidebar")
            .size_full()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .child(self.render_tabs(cx))
            .child(body);
        // The bottom bar takes space in the file tree view only.
        if self.tab == SidebarTab::Files {
            column = column.child(self.render_bottom_bar(cx));
        }
        column
    }
}

/// The outline context menu (`docs/design/workspace.md#outline-view`).
fn outline_menu(menu: PopupMenu, sidebar: &WeakEntity<Sidebar>, collapsible: bool) -> PopupMenu {
    let expand = |label: String, expanded: bool| {
        let sidebar = sidebar.clone();
        PopupMenuItem::new(label)
            .disabled(!collapsible)
            .on_click(move |_, _, cx| {
                sidebar
                    .update(cx, |s, cx| s.set_outline_expanded(expanded, cx))
                    .ok();
            })
    };
    menu.item(expand(t!("file.menu.expand_all").to_string(), true))
        .item(expand(t!("file.menu.collapse_all").to_string(), false))
        .separator()
        .item(
            PopupMenuItem::new(t!("sidebar.collapsible_outline").to_string())
                .checked(collapsible)
                .on_click(|_, _, cx| {
                    // The change reaches every window, this one included.
                    cx.defer(|cx| {
                        crate::features::preferences::update(cx, |p| {
                            p.file.collapsible_outline = !p.file.collapsible_outline;
                        });
                    });
                }),
        )
}

fn file_menu(
    menu: PopupMenu,
    sidebar: &WeakEntity<Sidebar>,
    path: &std::path::Path,
    is_dir: bool,
    can_undo: bool,
    view: FilesView,
) -> PopupMenu {
    let item = |label: &str, action: FileAction| {
        let sidebar = sidebar.clone();
        let path = path.to_path_buf();
        PopupMenuItem::new(label.to_owned()).on_click(move |_, window, cx| {
            let path = path.clone();
            sidebar
                .update(cx, |s, cx| s.file_action(action, path, is_dir, window, cx))
                .ok();
        })
    };
    let mut menu = menu;
    if !is_dir {
        menu = menu
            .item(item(&t!("file.menu.open"), FileAction::Open))
            .item(item(
                &t!("file.menu.open_new_window"),
                FileAction::OpenInNewWindow,
            ));
    }
    menu.item(item(&t!("file.menu.undo"), FileAction::Undo).disabled(!can_undo))
        .separator()
        .item(item(&t!("file.menu.new_file"), FileAction::NewFile))
        .item(item(&t!("file.menu.new_folder"), FileAction::NewFolder))
        .item(item(&t!("sidebar.search"), FileAction::Search))
        .item({
            let sidebar = sidebar.clone();
            let (label, next) = if view == FilesView::Tree {
                (t!("cmd.view.articles"), FilesView::List)
            } else {
                (t!("cmd.view.file_tree"), FilesView::Tree)
            };
            PopupMenuItem::new(label.to_string()).on_click(move |_, _, cx| {
                sidebar.update(cx, |s, cx| s.set_files_view(next, cx)).ok();
            })
        })
        .separator()
        .item(item(&t!("file.menu.rename"), FileAction::Rename))
        .item(item(&t!("file.menu.duplicate"), FileAction::Duplicate))
        .item(item(&t!("file.menu.delete"), FileAction::Delete))
        .separator()
        .item(item(&t!("file.menu.properties"), FileAction::Properties))
        .item(item(&t!("file.menu.copy_path"), FileAction::CopyPath))
        .item(item(
            &t!("file.menu.open_location"),
            FileAction::OpenLocation,
        ))
        .separator()
        .item(item(&t!("file.menu.expand_all"), FileAction::ExpandAll))
        .item(item(&t!("file.menu.collapse_all"), FileAction::CollapseAll))
}

/// Properties: path, size and modification time.
fn show_properties(path: &std::path::Path, window: &mut Window, cx: &mut App) {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map_or(0, std::fs::Metadata::len);
    let modified = meta
        .and_then(|m| m.modified().ok())
        .map(|t| {
            chrono::DateTime::<chrono::Local>::from(t)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let detail = t!(
        "file.properties_detail",
        path = path.display().to_string(),
        size = size,
        modified = modified
    )
    .to_string();
    let ok = t!("dialog.ok").to_string();
    drop(window.prompt(PromptLevel::Info, &name, Some(&detail), &[ok.as_str()], cx));
}

/// One flowing line of plain text for the articles view: line breaks and
/// blank lines collapse, and leading block markers (`#`, `>`, list bullets)
/// are dropped.
fn plain_excerpt(raw: &str) -> String {
    let mut out = String::new();
    for line in raw.lines() {
        let mut t = line.trim();
        t = t
            .trim_start_matches('#')
            .trim_start_matches('>')
            .trim_start();
        for bullet in ["- ", "* ", "+ "] {
            if let Some(rest) = t.strip_prefix(bullet) {
                t = rest;
            }
        }
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::plain_excerpt;

    #[test]
    fn excerpts_flow_as_plain_text() {
        assert_eq!(
            plain_excerpt(
                "# Alpha

The quick fox.
> quoted
- item
"
            ),
            "Alpha The quick fox. quoted item"
        );
    }
}
