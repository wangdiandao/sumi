//! Insert Table dialog (`docs/design/editing.md#table-editing`):
//! columns and rows including the header; Enter inserts, Escape cancels.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::form::{Field, v_form};
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use std::ops::RangeInclusive;

const COLUMNS: RangeInclusive<usize> = 1..=40;
/// Rows including the header; a table has at least one data row.
const ROWS: RangeInclusive<usize> = 2..=99;
const DEFAULT_COLUMNS: usize = 3;
const DEFAULT_ROWS: usize = 4;

/// Dialog outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableDialogEvent {
    /// Insert a table of this size (rows include the header).
    Insert { cols: usize, rows: usize },
    /// Escape or Cancel.
    Cancel,
}

/// Dialog state.
pub struct TableDialog {
    cols: Entity<InputState>,
    rows: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TableDialogEvent> for TableDialog {}

impl TableDialog {
    /// Opens with the default size and the columns field focused.
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let mut field = |value: usize| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()))
        };
        let (cols, rows) = (field(DEFAULT_COLUMNS), field(DEFAULT_ROWS));
        let subs = [&cols, &rows]
            .map(|input| {
                cx.subscribe(input, |_, _, ev: &InputEvent, cx| {
                    if let InputEvent::Change = ev {
                        cx.notify();
                    }
                })
            })
            .into();
        cols.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        Self {
            cols,
            rows,
            _subscriptions: subs,
        }
    }

    /// The entered size, `None` when a value is out of range.
    fn size(&self, cx: &App) -> Option<(usize, usize)> {
        let value = |input: &Entity<InputState>, range: &RangeInclusive<usize>| {
            let n = input.read(cx).value().trim().parse().ok()?;
            range.contains(&n).then_some(n)
        };
        Some((value(&self.cols, &COLUMNS)?, value(&self.rows, &ROWS)?))
    }

    fn submit(&mut self, cx: &mut Context<'_, Self>) {
        if let Some((cols, rows)) = self.size(cx) {
            cx.emit(TableDialogEvent::Insert { cols, rows });
        }
    }

    #[cfg(test)]
    pub(super) fn set_for_test(
        &self,
        cols: &str,
        rows: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        for (input, value) in [(&self.cols, cols), (&self.rows, rows)] {
            input.update(cx, |s, cx| s.set_value(value.to_owned(), window, cx));
        }
    }
}

impl Render for TableDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let label = |key: &str, range: &RangeInclusive<usize>| {
            format!("{} ({}–{})", t!(key), range.start(), range.end())
        };
        let (cols, rows) = (
            label("table_dialog.columns", &COLUMNS),
            label("table_dialog.rows", &ROWS),
        );
        let valid = self.size(cx).is_some();
        v_flex()
            .id("table-dialog")
            .key_context("TableDialog")
            .w(crate::theme::ui_px(320.))
            .p_4()
            .gap_3()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .shadow_lg()
            // Before the input sees it: a single-line input passes Enter on,
            // and its text would replace the selected value.
            .capture_action(cx.listener(|this, _: &Enter, _, cx| {
                cx.stop_propagation();
                this.submit(cx);
            }))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(TableDialogEvent::Cancel)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("cmd.table.insert").to_string()),
            )
            .child(
                v_form()
                    .child(
                        Field::new()
                            .label(cols.clone())
                            .child(Input::new(&self.cols).aria_label(cols)),
                    )
                    .child(
                        Field::new()
                            .label(rows.clone())
                            .child(Input::new(&self.rows).aria_label(rows)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("table-dialog-cancel")
                            .small()
                            .label(t!("dialog.cancel").to_string())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(TableDialogEvent::Cancel);
                            })),
                    )
                    .child(
                        Button::new("table-dialog-insert")
                            .small()
                            .primary()
                            .disabled(!valid)
                            .label(t!("table_dialog.insert").to_string())
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }
}
