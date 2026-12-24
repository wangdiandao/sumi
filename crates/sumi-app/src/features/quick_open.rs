//! Quick Open (`docs/design/workspace.md#quick-open`,
//! `docs/design/interface.md#quick-open`): a floating panel centered in
//! the window at the top of the content viewport. Matching and ranking
//! follow `sumi_workspace::QuickOpenIndex`; recent files are listed first.

use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::path::PathBuf;
use sumi_workspace::{QuickOpenIndex, QuickOpenItem};

/// Panel outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickOpenEvent {
    /// Open this file.
    Open(PathBuf),
    /// Escape or focus lost.
    Dismiss,
}

/// Quick Open state.
pub struct QuickOpen {
    input: Entity<InputState>,
    index: QuickOpenIndex,
    recent: Vec<PathBuf>,
    items: Vec<QuickOpenItem>,
    selected: usize,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<QuickOpenEvent> for QuickOpen {}

impl QuickOpen {
    /// Creates the panel over the workspace documents and recent files.
    pub fn new(
        root: Option<PathBuf>,
        documents: Vec<PathBuf>,
        recent: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("quick_open.placeholder").to_string())
        });
        let subs =
            vec![
                cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
                    InputEvent::Change => this.update_items(cx),
                    InputEvent::PressEnter { .. } => this.confirm(cx),
                    InputEvent::Blur => cx.emit(QuickOpenEvent::Dismiss),
                    InputEvent::Focus => {}
                }),
            ];
        let index = QuickOpenIndex::new(root.as_deref(), documents);
        let mut this = Self {
            input,
            index,
            recent,
            items: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            _subscriptions: subs,
        };
        this.update_items(cx);
        this
    }

    /// Focuses the query input.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn update_items(&mut self, cx: &mut Context<'_, Self>) {
        let query = self.input.read(cx).value().to_string();
        self.items = self
            .index
            .query(&query, self.recent.iter().map(PathBuf::as_path));
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(item) = self.items.get(self.selected) {
            cx.emit(QuickOpenEvent::Open(item.path.clone()));
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.selected = (self.selected as isize + delta).rem_euclid(n as isize) as usize;
        cx.notify();
    }
}

impl Render for QuickOpen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let accent = cx.theme().accent;
        let muted = cx.theme().muted_foreground;
        // Groups: recent files, then file search results (at most 100 rows).
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut group: Option<bool> = None;
        for (ix, item) in self.items.iter().enumerate() {
            if group != Some(item.recent) {
                group = Some(item.recent);
                let title = if item.recent {
                    t!("quick_open.recent")
                } else {
                    t!("quick_open.files")
                };
                rows.push(
                    div()
                        .px_3()
                        .pt_1()
                        .text_xs()
                        .text_color(muted)
                        .child(title.to_string())
                        .into_any_element(),
                );
            }
            let path = item.path.clone();
            rows.push(
                v_flex()
                    .id(("quick-open-row", ix))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .when(ix == self.selected, |d| d.bg(accent))
                    .hover(|s| s.bg(accent))
                    .child(div().text_sm().truncate().child(item.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(item.relative.display().to_string()),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(QuickOpenEvent::Open(path.clone()));
                    }))
                    .into_any_element(),
            );
        }
        let list = v_flex()
            .id("quick-open-list")
            .max_h(crate::theme::ui_px(400.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows);
        v_flex()
            .id("quick-open")
            .key_context("QuickOpen")
            .w(crate::theme::ui_px(560.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .shadow_lg()
            .p_2()
            .gap_1()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.step(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.step(1, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(QuickOpenEvent::Dismiss)))
            .child(Input::new(&self.input))
            .child(list)
            .when(self.items.is_empty(), |d| {
                d.child(
                    h_flex()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("quick_open.empty").to_string()),
                )
            })
    }
}
