//! Status bar (`docs/design/interface.md#status-bar`): Source Code Mode
//! toggle on the left, spelling and word count on the right. In Source Code Mode the word
//! count and spelling are hidden and the toggle carries a text label as the exit entry.

use crate::commands::Run;
use crate::features::spelling::window::{STATUS_GROUP, WindowSpelling};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::*;
use rust_i18n::t;
use sumi_editor::{Editor, EditorEvent, Mode};

/// Status bar state.
pub struct StatusBar {
    editor: Entity<Editor>,
    words: usize,
    spelling: Entity<WindowSpelling>,
    _subscription: Subscription,
    _spelling: Subscription,
}

impl StatusBar {
    /// Creates the status bar for an editor.
    pub fn new(
        editor: Entity<Editor>,
        spelling: Entity<WindowSpelling>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let subscription = Self::subscribe(&editor, cx);
        let words = Self::count(&editor, cx);
        Self {
            editor,
            words,
            _spelling: cx.observe(&spelling, |_, _, cx| cx.notify()),
            spelling,
            _subscription: subscription,
        }
    }

    /// Follows a different editor (the window's session was replaced).
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self._subscription = Self::subscribe(&editor, cx);
        self.words = Self::count(&editor, cx);
        self.editor = editor;
        cx.notify();
    }

    fn subscribe(editor: &Entity<Editor>, cx: &mut Context<'_, Self>) -> Subscription {
        cx.subscribe(editor, |this, editor, ev: &EditorEvent, cx| {
            if matches!(ev, EditorEvent::Edited | EditorEvent::ModeChanged(_)) {
                this.words = Self::count(&editor, cx);
                cx.notify();
            }
        })
    }

    fn count(editor: &Entity<Editor>, cx: &App) -> usize {
        sumi_document::outline::document_statistics(editor.read(cx).document()).words
    }
}

impl Render for StatusBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let source = self.editor.read(cx).mode() == Mode::Source;
        let toggle = Button::new("status-source-mode")
            .ghost()
            .xsmall()
            .label(if source {
                t!("status.exit_source").to_string()
            } else {
                "</>".to_owned()
            })
            .tooltip(t!("status.source").to_string())
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(Run("view.source_mode")), cx)
            });
        let mut bar = h_flex()
            .id("status-bar")
            .group(STATUS_GROUP)
            .w_full()
            .h(crate::theme::ui_px(26.))
            .px_2()
            .justify_between()
            .text_xs()
            .child(toggle);
        if !source {
            bar = bar.child(
                h_flex()
                    .gap_2()
                    .children(self.spelling.read(cx).status_button(cx))
                    .child(
                        div()
                            .id("status-word-count")
                            .child(t!("status.words", count = self.words).to_string()),
                    ),
            );
        }
        bar
    }
}
