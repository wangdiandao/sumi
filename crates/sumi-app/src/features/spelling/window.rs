//! Spell checking in one window: the session, the language panel with its
//! anchor, the status bar button and the context menus.

use super::panel::{SpellPanel, SpellPanelClosed, WIDTH};
use super::session::{SpellSession, SpellState};
use super::{language_name, menu, service};
use crate::commands::Run;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::*;
use rust_i18n::t;
use std::cell::Cell;
use std::rc::Rc;
use sumi_editor::{Editor, Mode};

/// Group whose hover reveals the status bar button.
pub const STATUS_GROUP: &str = "status-bar";

/// Spell checking of a window. Does nothing when the application installed
/// no dictionaries.
pub struct WindowSpelling {
    session: Option<Entity<SpellSession>>,
    panel: Option<(Entity<SpellPanel>, Subscription)>,
    /// Where the status bar button was last drawn.
    button: Rc<Cell<Option<Bounds<Pixels>>>>,
    _session: Option<Subscription>,
}

/// Puts the spelling items on top of the Source Code Mode context menu.
fn hook_source_menu(editor: &Entity<Editor>, cx: &mut App) {
    let weak = editor.downgrade();
    editor.update(cx, |e, _| {
        e.set_source_menu(Rc::new(move |menu, _, cx| match weak.upgrade() {
            Some(editor) => menu::native(menu, &editor, cx),
            None => menu,
        }));
    });
}

impl WindowSpelling {
    /// Starts checking the window's document.
    pub fn new(editor: &Entity<Editor>, cx: &mut Context<'_, Self>) -> Self {
        let session = service::get(cx)
            .map(|service| cx.new(|cx| SpellSession::new(service, editor.clone(), cx)));
        hook_source_menu(editor, cx);
        let sub = session
            .as_ref()
            .map(|s| cx.observe(s, |_, _, cx| cx.notify()));
        Self {
            session,
            panel: None,
            button: Rc::default(),
            _session: sub,
        }
    }

    /// Follows a different editor (the window's session was replaced).
    pub fn set_editor(&mut self, editor: &Entity<Editor>, cx: &mut Context<'_, Self>) {
        hook_source_menu(editor, cx);
        if let Some(session) = &self.session {
            session.update(cx, |s, cx| s.set_editor(editor.clone(), cx));
        }
    }

    /// The checking state of the window.
    #[cfg(test)]
    pub fn session(&self) -> Option<&Entity<SpellSession>> {
        self.session.as_ref()
    }

    /// The open panel.
    #[cfg(test)]
    pub fn panel(&self) -> Option<&Entity<SpellPanel>> {
        self.panel.as_ref().map(|(p, _)| p)
    }

    /// `edit.spell_check`: opens or closes the language panel.
    pub fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.panel.is_some() {
            self.close_panel(true, window, cx);
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let panel = cx.new(|cx| SpellPanel::new(session, window, cx));
        let sub = cx.subscribe_in(
            &panel,
            window,
            |this, _, _: &SpellPanelClosed, window, cx| {
                this.close_panel(true, window, cx);
            },
        );
        panel.update(cx, |p, cx| p.focus(window, cx));
        self.panel = Some((panel, sub));
        cx.notify();
    }

    fn close_panel(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.panel = None;
        if refocus && let Some(session) = &self.session {
            let handle = session.read(cx).editor().read(cx).focus_handle(cx);
            handle.focus(window, cx);
        }
        cx.notify();
    }

    /// The panel above the status bar button, or in the bottom right corner
    /// when the button is not there (`anchored` is false).
    pub fn overlay(
        &self,
        anchored: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let (panel, _) = self.panel.as_ref()?;
        let view = window.viewport_size();
        let margin = px(8.);
        let button = self.button.get().filter(|_| anchored);
        let bottom = button.map_or(margin, |b| view.height - b.top() + px(4.));
        let right = button
            .map_or(margin, |b| view.width - b.right())
            .min(view.width - crate::theme::ui_px(WIDTH).to_pixels(window.rem_size()) - margin)
            .max(margin);
        let button = self.button.clone();
        Some(
            div()
                .absolute()
                .bottom(bottom)
                .right(right)
                .child(panel.clone())
                .on_mouse_down_out(cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    // The button itself toggles the panel.
                    let on_button =
                        anchored && button.get().is_some_and(|b| b.contains(&ev.position));
                    if !on_button {
                        this.close_panel(false, window, cx);
                    }
                }))
                .into_any_element(),
        )
    }

    /// The status bar button: hidden until the status bar is hovered or the
    /// state changes.
    pub fn status_button(&self, cx: &App) -> Option<AnyElement> {
        let session = self.session.as_ref()?.read(cx);
        let (label, warn) = match session.state() {
            SpellState::Off => (t!("spell.status.off"), false),
            SpellState::On(tag) => (t!("spell.status.on", name = language_name(tag)), false),
            SpellState::Missing(tag) => {
                (t!("spell.status.missing", name = language_name(tag)), true)
            }
            SpellState::Broken(tag) => (t!("spell.status.failed", name = language_name(tag)), true),
            SpellState::Downloading(p) => (
                t!(
                    "spell.downloading",
                    name = language_name(&p.tag),
                    percent = p.percent
                ),
                false,
            ),
        };
        let warn =
            warn || session.suggested().is_some() || session.service().read(cx).failure().is_some();
        let shown = self.panel.is_some() || session.wants_attention();
        let cell = self.button.clone();
        Some(
            div()
                .relative()
                .opacity(if shown { 1. } else { 0. })
                .group_hover(STATUS_GROUP, |s| s.opacity(1.))
                .child(
                    canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, (), _, _| {})
                        .absolute()
                        .size_full(),
                )
                .child(
                    Button::new("status-spelling")
                        .ghost()
                        .xsmall()
                        .label(label.to_string())
                        .text_color(if warn {
                            cx.theme().warning
                        } else {
                            cx.theme().foreground
                        })
                        .tooltip(t!("cmd.edit.spell_check").to_string())
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(Run("edit.spell_check")), cx);
                        }),
                )
                .into_any_element(),
        )
    }
}

/// The editor with the Live Preview context menu. Source Code Mode has the
/// code editor's own menu (see [`Editor::set_source_menu`]).
pub fn editor_area(editor: &Entity<Editor>) -> impl IntoElement + use<> {
    let weak = editor.downgrade();
    div()
        .id("editor-area")
        .size_full()
        .child(editor.clone())
        .context_menu(move |popup, window, cx| {
            let Some(editor) = weak.upgrade() else {
                return popup;
            };
            let e = editor.read(cx);
            if e.mode() == Mode::Source {
                return popup;
            }
            let focus = e.focus_handle(cx);
            menu::popup(popup.action_context(focus), &editor, window, cx)
        })
}
