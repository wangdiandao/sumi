//! Status bar (`docs/design/interface.md#status-bar`): Source Code Mode
//! toggle on the left, spelling and word count on the right. In Source Code Mode the word
//! count and spelling are hidden and the toggle carries a text label as the exit entry.

use crate::commands::Run;
use crate::features::spelling::window::{STATUS_GROUP, WindowSpelling};
use crate::features::word_count::WordCount;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::*;
use rust_i18n::t;
use sumi_editor::{Editor, EditorEvent, Mode};

/// Status bar state.
pub struct StatusBar {
    editor: Entity<Editor>,
    word_count: Entity<WordCount>,
    spelling: Entity<WindowSpelling>,
    _subscriptions: [Subscription; 3],
}

impl StatusBar {
    /// Creates the status bar for an editor.
    pub fn new(
        editor: Entity<Editor>,
        word_count: Entity<WordCount>,
        spelling: Entity<WindowSpelling>,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        Self {
            _subscriptions: [
                Self::subscribe(&editor, cx),
                cx.observe(&word_count, |_, _, cx| cx.notify()),
                cx.observe(&spelling, |_, _, cx| cx.notify()),
            ],
            editor,
            word_count,
            spelling,
        }
    }

    /// Follows a different editor (the window's session was replaced).
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self._subscriptions[0] = Self::subscribe(&editor, cx);
        self.editor = editor;
        cx.notify();
    }

    fn subscribe(editor: &Entity<Editor>, cx: &mut Context<'_, Self>) -> Subscription {
        cx.subscribe(editor, |_, _, ev: &EditorEvent, cx| {
            if matches!(ev, EditorEvent::ModeChanged(_)) {
                cx.notify();
            }
        })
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
                        Button::new("status-word-count")
                            .ghost()
                            .xsmall()
                            .label(self.word_count.read(cx).label(cx))
                            .tooltip(t!("status.word_count_tip").to_string())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.word_count.update(cx, |w, cx| w.cycle(cx));
                            })),
                    ),
            );
        }
        bar
    }
}
