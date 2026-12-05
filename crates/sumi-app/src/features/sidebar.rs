//! Sidebar (`docs/design/interface.md#sidebar`,
//! `docs/design/interface.md#file-tree-file-list`): the Files page (file
//! tree of the workspace folder, or an "Open Folder" entry) and the Outline
//! page (headings of the current document, indented by level).

use crate::commands::Run;
use crate::features::workspace::{Workspace, WorkspaceChanged};
use crate::features::workspace_search::{OpenMatch, WorkspaceSearch};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::path::PathBuf;
use std::rc::Rc;
use sumi_document::outline::{HeadingEntry, heading_index};
use sumi_editor::{Editor, EditorEvent};
use sumi_workspace::{EntryKind, TreeRow};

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

/// What the window does for the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarEvent {
    /// Open a file from the tree.
    Open(PathBuf),
    /// Move the caret to a document offset (outline entry).
    JumpTo(usize),
    /// Open a file and select a range (search result).
    OpenAt(PathBuf, std::ops::Range<usize>),
}

/// Sidebar state.
pub struct Sidebar {
    editor: Entity<Editor>,
    workspace: Entity<Workspace>,
    tab: SidebarTab,
    rows: Rc<Vec<TreeRow>>,
    outline: Rc<Vec<HeadingEntry>>,
    list: UniformListScrollHandle,
    search: Entity<WorkspaceSearch>,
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
            list: UniformListScrollHandle::new(),
            search,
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

    /// Shows the Search page with the query focused (Primary+Shift+F).
    pub fn show_search(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.tab = SidebarTab::Search;
        let input = self.search.read(cx).focus_handle(cx);
        input.focus(window, cx);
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

    fn render_files(&self, cx: &mut Context<'_, Self>) -> AnyElement {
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
                        h_flex()
                            .id(("tree-row", ix))
                            .h(px(26.))
                            .pl(px(8. + 14. * row.level as f32))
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
                                    .w(px(14.))
                                    .text_color(muted)
                                    .children(arrow.map(|a| Icon::new(a).xsmall())),
                            )
                            .child(Icon::new(icon).small().text_color(muted))
                            .child(div().truncate().child(row.name))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if is_dir {
                                    let p = path.clone();
                                    this.workspace.update(cx, |w, cx| w.toggle(&p, cx));
                                } else {
                                    cx.emit(SidebarEvent::Open(path.clone()));
                                }
                            }))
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
        let min_level = self.outline.iter().map(|h| h.level).min().unwrap_or(1);
        v_flex()
            .id("sidebar-outline-list")
            .flex_1()
            .overflow_y_scroll()
            .children(self.outline.iter().enumerate().map(|(ix, h)| {
                let at = h.range.start;
                div()
                    .id(("outline-row", ix))
                    .pl(px(12. + 14. * f32::from(h.level - min_level)))
                    .pr_2()
                    .py_1()
                    .text_sm()
                    .truncate()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().accent))
                    .child(h.text.clone())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SidebarEvent::JumpTo(at))))
            }))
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
        h_flex().h(px(30.)).px_2().justify_center().child(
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
    }
}

impl Render for Sidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let body = match self.tab {
            SidebarTab::Files => self.render_files(cx),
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
