//! The language panel (`docs/design/interface.md#status-bar`), anchored
//! above the spelling button: a filter box, the language list and an entry
//! to Preferences.

use super::language_name;
use super::service::AfterDownload;
use super::session::{SpellSession, SpellState, store_setting};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use sumi_spell::{LanguageTag, SpellSetting, catalog};

/// Panel width at 100 % zoom.
pub const WIDTH: f32 = 320.;

/// The panel closed (choice made, Escape, click outside).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellPanelClosed;

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What choosing it sets.
    pub setting: SpellSetting,
    /// Label.
    pub label: String,
    /// Usable without a download.
    pub installed: bool,
}

/// The language panel.
pub struct SpellPanel {
    session: Entity<SpellSession>,
    input: Entity<InputState>,
    rows: Vec<Row>,
    selected: usize,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SpellPanelClosed> for SpellPanel {}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.)
}

impl SpellPanel {
    /// Creates the panel for a window.
    pub fn new(
        session: Entity<SpellSession>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("spell.filter").to_string()));
        let subs = vec![
            cx.subscribe(&input, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Change => {
                    this.selected = 0;
                    this.scroll.scroll_to_item(0);
                    this.update_rows(cx);
                }
                InputEvent::PressEnter { .. } => this.choose(this.selected, cx),
                _ => {}
            }),
            cx.observe(&session, |this, _, cx| this.update_rows(cx)),
        ];
        let mut this = Self {
            session,
            input,
            rows: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            _subscriptions: subs,
        };
        this.update_rows(cx);
        // Starts on the current choice.
        let current = this.session.read(cx).setting().clone();
        this.selected = this
            .rows
            .iter()
            .position(|r| r.setting == current)
            .unwrap_or(0);
        this.scroll.scroll_to_item(this.selected);
        this
    }

    /// Focuses the filter box.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// The rows for the current filter: Auto-detect and Disabled, installed
    /// languages, then the ones to download.
    fn update_rows(&mut self, cx: &mut Context<'_, Self>) {
        let needle = self.input.read(cx).value().trim().to_lowercase();
        let service = self.session.read(cx).service().read(cx);
        let mut rows = vec![
            Row {
                setting: SpellSetting::Auto,
                label: t!("spell.auto").to_string(),
                installed: true,
            },
            Row {
                setting: SpellSetting::Disabled,
                label: t!("spell.disabled").to_string(),
                installed: true,
            },
        ];
        rows.retain(|r| needle.is_empty() || r.label.to_lowercase().contains(&needle));
        let mut languages: Vec<Row> = catalog()
            .iter()
            .filter_map(|e| {
                let (tag, label) = (e.tag(), language_name(&e.tag()));
                let shown = needle.is_empty()
                    || tag.as_str().to_lowercase().contains(&needle)
                    || e.name().to_lowercase().contains(&needle)
                    || label.to_lowercase().contains(&needle);
                let installed = service.is_installed(&tag);
                (shown && (installed || service.download_size(&tag).is_some())).then_some(Row {
                    installed,
                    setting: SpellSetting::Language(tag),
                    label,
                })
            })
            .collect();
        languages.sort_by_key(|r| !r.installed);
        rows.extend(languages);
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        self.rows = rows;
        cx.notify();
    }

    /// Rows shown now.
    #[cfg(test)]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    fn step(&mut self, delta: isize, cx: &mut Context<'_, Self>) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        self.selected = (self.selected as isize + delta).rem_euclid(n as isize) as usize;
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    /// Selects a row: stored at once, or after its dictionary is downloaded.
    pub fn choose(&mut self, ix: usize, cx: &mut Context<'_, Self>) {
        let Some(row) = self.rows.get(ix).cloned() else {
            return;
        };
        self.selected = ix;
        if row.installed {
            let value = row.setting.to_pref();
            // A choice made now wins over a download that would select
            // another language later.
            let service = self.session.read(cx).service().clone();
            service.update(cx, |s, cx| s.cancel_download(cx));
            cx.defer(move |cx| store_setting(&value, cx));
            cx.emit(SpellPanelClosed);
        } else if let SpellSetting::Language(tag) = row.setting {
            self.download(tag, AfterDownload::Select, cx);
        }
    }

    fn download(&mut self, tag: LanguageTag, after: AfterDownload, cx: &mut Context<'_, Self>) {
        let service = self.session.read(cx).service().clone();
        service.update(cx, |s, cx| s.download(tag, after, cx));
        cx.notify();
    }

    /// Downloads the dictionary the banner offers: the detected language, or
    /// the selected one that is missing.
    pub fn download_offered(&mut self, cx: &mut Context<'_, Self>) {
        let session = self.session.read(cx);
        let tag = match (session.suggested(), session.state()) {
            (Some(tag), _) | (None, SpellState::Missing(tag)) => tag.clone(),
            _ => return,
        };
        self.download(tag, AfterDownload::KeepSetting, cx);
    }

    /// Progress, the last failure, or a dictionary to download.
    fn banner(&self, cx: &mut Context<'_, Self>) -> Option<AnyElement> {
        let session = self.session.read(cx);
        let service = session.service().read(cx);
        let row = h_flex()
            .id("spell-banner")
            .px_2()
            .py_1()
            .gap_2()
            .text_sm()
            .rounded_sm()
            .bg(cx.theme().muted);
        if let SpellState::Downloading(p) = session.state() {
            let text = t!(
                "spell.downloading",
                name = language_name(&p.tag),
                percent = p.percent
            );
            return Some(
                row.child(div().flex_1().child(text.to_string()))
                    .child(
                        Button::new("spell-cancel")
                            .xsmall()
                            .label(t!("dialog.cancel").to_string())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let service = this.session.read(cx).service().clone();
                                service.update(cx, |s, cx| s.cancel_download(cx));
                            })),
                    )
                    .into_any_element(),
            );
        }
        let failed = service.failure().map(|(tag, reason)| {
            let head = t!("spell.download_failed", name = language_name(tag));
            div()
                .text_color(cx.theme().danger)
                .child(format!("{head} {reason}"))
        });
        let (text, offer) = match (session.suggested(), session.state()) {
            (Some(tag), _) => (
                Some(t!("spell.detected", name = language_name(tag)).to_string()),
                Some(tag),
            ),
            (None, SpellState::Missing(tag)) => (
                Some(t!("spell.missing", name = language_name(tag)).to_string()),
                Some(tag),
            ),
            (None, SpellState::Broken(tag)) => (
                Some(t!("spell.load_failed", name = language_name(tag)).to_string()),
                None,
            ),
            _ => (None, None),
        };
        if failed.is_none() && text.is_none() {
            return None;
        }
        let size = offer.and_then(|t| service.download_size(t));
        Some(
            row.child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .children(failed)
                    .children(text),
            )
            .children(size.map(|size| {
                Button::new("spell-download")
                    .primary()
                    .xsmall()
                    .label(t!("spell.download").to_string())
                    .tooltip(t!("spell.download_size", size = megabytes(size)).to_string())
                    .on_click(cx.listener(|this, _, _, cx| this.download_offered(cx)))
            }))
            .into_any_element(),
        )
    }
}

impl Render for SpellPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let banner = self.banner(cx);
        let (accent, muted) = (cx.theme().accent, cx.theme().muted_foreground);
        let session = self.session.read(cx);
        let service = session.service().read(cx);
        let mut rows: Vec<AnyElement> = Vec::with_capacity(self.rows.len());
        for (ix, row) in self.rows.iter().enumerate() {
            let current = row.setting == *session.setting();
            let label = if row.setting == SpellSetting::Auto && current {
                t!(
                    "spell.auto_now",
                    name = language_name(session.auto_language())
                )
                .to_string()
            } else {
                row.label.clone()
            };
            let size = match &row.setting {
                SpellSetting::Language(tag) if !row.installed => service.download_size(tag),
                _ => None,
            };
            rows.push(
                h_flex()
                    .id(("spell-row", ix))
                    // A list option has no default action, so assistive
                    // technology could not choose it.
                    .role(Role::Button)
                    .aria_label(SharedString::from(label.clone()))
                    .when(current, |d| {
                        d.aria_description(t!("spell.current").to_string())
                    })
                    .px_2()
                    .py_1()
                    .gap_2()
                    .text_sm()
                    .cursor_pointer()
                    .rounded_sm()
                    .when(ix == self.selected, |d| d.bg(accent))
                    .hover(|s| s.bg(accent))
                    .child(
                        div()
                            .flex_none()
                            .w(crate::theme::ui_px(16.))
                            .when(current, |d| d.child(Icon::new(IconName::Check).small())),
                    )
                    .child(div().flex_1().truncate().child(label))
                    .children(size.map(|size| {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("spell.download_size", size = megabytes(size)).to_string())
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(ix, cx)))
                    .into_any_element(),
            );
        }
        let empty = rows.is_empty();
        v_flex()
            .id("spell-panel")
            .key_context("SpellPanel")
            .occlude()
            .w(crate::theme::ui_px(WIDTH))
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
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
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(SpellPanelClosed)))
            .child(Input::new(&self.input).small())
            .children(banner)
            .child(
                v_flex()
                    .id("spell-languages")
                    .max_h(crate::theme::ui_px(260.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .when(empty, |d| {
                d.child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("spell.none").to_string()),
                )
            })
            .child(
                h_flex().child(
                    Button::new("spell-preferences")
                        .ghost()
                        .xsmall()
                        .label(t!("spell.preferences").to_string())
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(SpellPanelClosed);
                            cx.defer(crate::features::preferences::open);
                        })),
                ),
            )
    }
}
