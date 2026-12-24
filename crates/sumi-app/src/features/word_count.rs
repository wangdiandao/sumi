//! Word and character statistics
//! (`docs/design/workspace.md#word-character-statistics`): the figure in the
//! status bar and the popover with the whole document and the selection.

use crate::commands::Run;
use crate::shell::state::AppState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use sumi_document::outline::{Statistics, count, document_statistics};
use sumi_editor::{Editor, EditorEvent};

/// The figure the status bar shows; clicking cycles through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Metric {
    /// Words.
    #[default]
    Words,
    /// Characters of the Markdown source.
    Characters,
    /// Lines.
    Lines,
    /// Reading time.
    ReadingTime,
}

impl Metric {
    const ALL: [Self; 4] = [
        Self::Words,
        Self::Characters,
        Self::Lines,
        Self::ReadingTime,
    ];

    fn next(self) -> Self {
        match self {
            Self::Words => Self::Characters,
            Self::Characters => Self::Lines,
            Self::Lines => Self::ReadingTime,
            Self::ReadingTime => Self::Words,
        }
    }

    fn title(self) -> String {
        match self {
            Self::Words => t!("statistics.words"),
            Self::Characters => t!("statistics.characters"),
            Self::Lines => t!("statistics.lines"),
            Self::ReadingTime => t!("statistics.reading_time"),
        }
        .to_string()
    }

    fn value(self, s: &Statistics, reading_speed: u16) -> String {
        match self {
            Self::Words => s.words.to_string(),
            Self::Characters => s.characters.to_string(),
            Self::Lines => s.lines.to_string(),
            Self::ReadingTime => match s.reading_minutes(u32::from(reading_speed)) {
                Some(n) => t!("statistics.minutes", count = n).to_string(),
                None => t!("statistics.under_a_minute").to_string(),
            },
        }
    }
}

/// Statistics of one window's document.
pub struct WordCount {
    editor: Entity<Editor>,
    document: Statistics,
    metric: Metric,
    open: bool,
    _subscription: Subscription,
}

impl WordCount {
    /// Statistics of `editor`'s document, popover closed.
    pub fn new(editor: Entity<Editor>, cx: &mut Context<'_, Self>) -> Self {
        let subscription = Self::subscribe(&editor, cx);
        let document = document_statistics(editor.read(cx).document());
        Self {
            editor,
            document,
            metric: Metric::default(),
            open: false,
            _subscription: subscription,
        }
    }

    /// Follows a different editor (the window's session was replaced).
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self._subscription = Self::subscribe(&editor, cx);
        self.document = document_statistics(editor.read(cx).document());
        self.editor = editor;
        cx.notify();
    }

    fn subscribe(editor: &Entity<Editor>, cx: &mut Context<'_, Self>) -> Subscription {
        cx.subscribe(editor, |this, editor, ev: &EditorEvent, cx| match ev {
            EditorEvent::Edited | EditorEvent::ModeChanged(_) => {
                this.document = document_statistics(editor.read(cx).document());
                cx.notify();
            }
            EditorEvent::SelectionChanged if this.open => cx.notify(),
            _ => {}
        })
    }

    /// Whether the popover is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// "View → Toggle Word Count Popover".
    pub fn toggle(&mut self, cx: &mut Context<'_, Self>) {
        self.open = !self.open;
        cx.notify();
    }

    /// Clicking the status bar figure shows the next one.
    pub fn cycle(&mut self, cx: &mut Context<'_, Self>) {
        self.metric = self.metric.next();
        cx.notify();
    }

    /// The status bar text.
    pub fn label(&self, cx: &App) -> String {
        let speed = AppState::get(cx).prefs.appearance.reading_speed;
        let value = self.metric.value(&self.document, speed);
        match self.metric {
            Metric::Words => t!("status.words", count = value).to_string(),
            Metric::Characters => t!("status.characters", count = value).to_string(),
            Metric::Lines => t!("status.lines", count = value).to_string(),
            Metric::ReadingTime => value,
        }
    }

    /// Popover rows: title, whole document, selection.
    pub fn rows(&self, cx: &App) -> Vec<[String; 3]> {
        let speed = AppState::get(cx).prefs.appearance.reading_speed;
        let editor = self.editor.read(cx);
        let sel = editor.selection();
        let (start, end) = (sel.start(), sel.anchor.max(sel.focus));
        let selected: String = editor
            .document()
            .text()
            .chars()
            .skip(start)
            .take(end - start)
            .collect();
        let selection = (start < end).then(|| count(&selected));
        Metric::ALL
            .iter()
            .map(|m| {
                [
                    m.title(),
                    m.value(&self.document, speed),
                    selection
                        .as_ref()
                        .map_or_else(|| "–".to_owned(), |s| m.value(s, speed)),
                ]
            })
            .collect()
    }
}

impl Render for WordCount {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if !self.open {
            return div().id("word-count-closed");
        }
        let theme = cx.theme();
        let column = |text: String| div().w(crate::theme::ui_px(88.)).text_right().child(text);
        let head = h_flex()
            .text_color(theme.muted_foreground)
            .child(div().flex_1())
            .child(column(t!("statistics.document").to_string()))
            .child(column(t!("statistics.selection").to_string()));
        let rows = self.rows(cx).into_iter().map(|[title, doc, sel]| {
            h_flex()
                .child(div().flex_1().child(title))
                .child(column(doc))
                .child(column(sel))
        });
        v_flex()
            .id("word-count-popover")
            .debug_selector(|| "word-count".to_owned())
            .occlude()
            .w(crate::theme::ui_px(320.))
            .p_3()
            .gap_1()
            .text_sm()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .shadow_md()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(t!("statistics.title").to_string()),
                    )
                    .child(
                        Button::new("word-count-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(t!("find.close_bar").to_string())
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(Run("view.word_count")), cx);
                            }),
                    ),
            )
            .child(head)
            .children(rows)
    }
}
