//! View-menu display modes of one window — Read-Only Mode, Focus Mode and
//! Typewriter Mode — and the application-wide interface zoom with its
//! indicator (`docs/design/interface.md#display-modes-zoom-preview`).
//!
//! The modes are session state of the window (never Preferences); the
//! zoom level is the `appearance.zoom` preference.

use crate::shell::state::AppState;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::*;
use rust_i18n::t;
use std::time::Duration;
use sumi_config::SessionState;
use sumi_config::zoom::{self, Throttle};
use sumi_editor::{Editor, Mode};

/// How long the zoom indicator stays (`docs/design/quality.md`); a new
/// zoom action restarts it.
pub const INDICATOR_TIME: Duration = Duration::from_millis(3000);

/// The Ctrl+wheel throttle, shared by all windows.
#[derive(Default)]
struct WheelZoom(Throttle);

impl Global for WheelZoom {}

/// Display modes of one window and its zoom indicator.
pub struct DisplayModes {
    editor: Entity<Editor>,
    state: SessionState,
    /// The "keep in the middle" setting Typewriter Mode runs with.
    keep_center: bool,
    indicator: Option<(u16, Task<()>)>,
}

impl DisplayModes {
    /// Modes for a window showing `editor` (all off).
    pub fn new(editor: Entity<Editor>) -> Self {
        Self {
            editor,
            state: SessionState::default(),
            keep_center: true,
            indicator: None,
        }
    }

    /// The session state, for menu check marks.
    pub fn session(&self, cx: &App) -> SessionState {
        SessionState {
            source_mode: self.editor.read(cx).mode() == Mode::Source,
            ..self.state
        }
    }

    /// The window shows another document: the modes carry over.
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self.editor = editor;
        self.apply(cx);
    }

    /// The zoom percentage currently shown by the indicator.
    pub fn indicator(&self) -> Option<u16> {
        self.indicator.as_ref().map(|(p, _)| *p)
    }

    /// Applies the modes to the editor, with the current Preferences.
    pub fn apply(&mut self, cx: &mut Context<'_, Self>) {
        let s = self.state;
        let keep_center = AppState::get(cx).prefs.editor.typewriter_keep_center;
        let changed = keep_center != self.keep_center;
        self.keep_center = keep_center;
        self.editor.update(cx, |e, cx| {
            e.set_read_only(s.read_only, cx);
            e.set_focus_mode(s.focus_mode, cx);
            if e.typewriter_mode() != s.typewriter_mode || (s.typewriter_mode && changed) {
                e.set_typewriter_mode(s.typewriter_mode, keep_center, cx);
            }
        });
    }

    /// Runs one of the display commands; `false` when `id` is not one.
    /// Menus, shortcuts and the Ctrl+wheel all end up here.
    pub fn run(&mut self, id: &str, cx: &mut Context<'_, Self>) -> bool {
        let current = AppState::get(cx).prefs.appearance.zoom;
        let level = match id {
            "view.read_only" => {
                self.state.read_only = !self.state.read_only;
                None
            }
            "view.focus_mode" => {
                self.state.focus_mode = !self.state.focus_mode;
                None
            }
            "view.typewriter_mode" => {
                self.state.typewriter_mode = !self.state.typewriter_mode;
                None
            }
            "view.zoom_in" => Some(zoom::zoom_in(current)),
            "view.zoom_out" => Some(zoom::zoom_out(current)),
            "view.actual_size" => Some(1.0),
            _ => return false,
        };
        match level {
            Some(level) => self.set_zoom(level, cx),
            None => {
                self.apply(cx);
                // Menu check marks follow the active window.
                cx.defer(crate::bootstrap::refresh_menus);
            }
        }
        cx.notify();
        true
    }

    /// Ctrl+mouse wheel zoom: only when the preference is on, throttled
    /// leading-only (`docs/design/interface.md#zoom`).
    pub fn on_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<'_, Self>) {
        let state = AppState::get(cx);
        if !ev.modifiers.control || !state.prefs.appearance.ctrl_wheel_zoom {
            return;
        }
        let dy = ev.delta.pixel_delta(px(16.)).y;
        if dy == px(0.) {
            return;
        }
        let now = state.now_ms();
        if !cx.default_global::<WheelZoom>().0.allow(now) {
            return;
        }
        self.run(
            if dy > px(0.) {
                "view.zoom_in"
            } else {
                "view.zoom_out"
            },
            cx,
        );
    }

    /// Stores the zoom level, applies it to every window and shows the
    /// indicator in this one.
    fn set_zoom(&mut self, level: f32, cx: &mut Context<'_, Self>) {
        cx.update_global::<AppState, _>(|s, _| {
            s.prefs.appearance.zoom = level;
            s.save_preferences();
        });
        // Every window (this one included) restyles after this update.
        cx.defer(apply_zoom);
        let percent = zoom::percent(level);
        let hide = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INDICATOR_TIME).await;
            this.update(cx, |this, cx| {
                this.indicator = None;
                cx.notify();
            })
            .ok();
        });
        self.indicator = Some((percent, hide));
    }
}

/// Applies the zoom preference: the UI rem size (gpui-component controls,
/// menu bar, sidebar, status bar) and the editor style of every window.
pub fn apply_zoom(cx: &mut App) {
    let (theme, zoom) = {
        let s = AppState::get(cx);
        (s.theme.clone(), s.prefs.appearance.zoom)
    };
    crate::theme::apply_ui(&theme, zoom, None, cx);
    let windows = AppState::get(cx).windows.clone();
    for (handle, view) in windows {
        if let Some(view) = view.upgrade() {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.refresh_style(window, cx));
            });
        }
    }
    cx.refresh_windows();
}

impl Render for DisplayModes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        // Covers the content viewport without taking its mouse events.
        div()
            .absolute()
            .inset_0()
            .children(self.indicator().map(|p| Self::render_indicator(p, cx)))
            .children(self.render_exit_buttons(cx))
    }
}

impl DisplayModes {
    /// The commands of the buttons that turn off Focus and Typewriter Mode
    /// (`docs/design/interface.md#typewriter-mode`), when the preference
    /// shows them.
    pub fn exit_buttons(&self, cx: &App) -> Vec<&'static str> {
        if !AppState::get(cx).prefs.editor.show_mode_exit_button {
            return Vec::new();
        }
        [
            (self.state.focus_mode, "view.focus_mode"),
            (self.state.typewriter_mode, "view.typewriter_mode"),
        ]
        .into_iter()
        .filter_map(|(on, id)| on.then_some(id))
        .collect()
    }

    fn render_exit_buttons(&self, cx: &mut Context<'_, Self>) -> Option<impl IntoElement + use<>> {
        let buttons = self.exit_buttons(cx);
        (!buttons.is_empty()).then(|| {
            div()
                .debug_selector(|| "mode-exit".to_owned())
                .absolute()
                .top(crate::theme::ui_px(12.))
                .right(crate::theme::ui_px(20.))
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .children(buttons.into_iter().map(|id| {
                    Button::new(id)
                        .outline()
                        .small()
                        .label(t!(format!("exit.{id}")).to_string())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run(id, cx);
                        }))
                }))
        })
    }

    /// Zoom indicator: centered at the top of the content viewport.
    fn render_indicator(percent: u16, cx: &App) -> impl IntoElement + use<> {
        let theme = AppState::get(cx).theme.clone();
        div()
            .absolute()
            .top(crate::theme::ui_px(12.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .id("zoom-indicator")
                    .px(crate::theme::ui_px(12.))
                    .py(crate::theme::ui_px(4.))
                    .rounded(crate::theme::ui_px(4.))
                    .border_1()
                    .border_color(crate::theme::hsla(theme.colors.border))
                    .bg(crate::theme::hsla(theme.colors.background))
                    .text_sm()
                    .child(t!("view.zoom_indicator", percent = percent).to_string()),
            )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::commands::Run;
    use crate::shell::state::AppState;
    use crate::shell::window::SumiWindow;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::{Entity, Focusable as _, TestAppContext, VisualTestContext, px};
    use std::path::Path;

    fn setup<'a>(
        dir: &Path,
        cx: &'a mut TestAppContext,
    ) -> (Entity<SumiWindow>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys(sumi_editor::bindings());
            let state = AppState::new(
                sumi_config::Preferences::default(),
                Some(sumi_config::AppDirs::at(dir.join("app"))),
                sumi_theme::ThemeRegistry::builtin(),
                sumi_workspace::RecentItems::default(),
                sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
                None,
            );
            let bindings = crate::commands::bindings(&state.keymap, cx);
            cx.bind_keys(bindings);
            cx.set_global(state);
        });
        let session = cx.update(|cx| {
            let s = cx.global_mut::<AppState>();
            let id = s.next_document_id();
            sumi_persist::Session::untitled(id, &s.prefs, sumi_document::EditSettings::default())
        });
        let (view, vcx) =
            cx.add_window_view(move |window, cx| SumiWindow::new(session, window, cx));
        let handle = vcx.update(|window, _| window.window_handle());
        let weak = view.downgrade();
        vcx.update(|window, cx| {
            cx.global_mut::<AppState>().windows.push((handle, weak));
            let focus = view.read(cx).editor_for_test().read(cx).focus_handle(cx);
            focus.focus(window, cx);
        });
        vcx.run_until_parked();
        (view, vcx)
    }

    #[gpui_kit::test]
    fn zoom_commands_step_apply_and_persist(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let (view, vcx) = setup(dir.path(), cx);
        let display = vcx.update(|_, cx| view.read(cx).display_for_test());
        vcx.dispatch_action(Run("view.zoom_in"));
        vcx.run_until_parked();
        let zoom = vcx.update(|_, cx| AppState::get(cx).prefs.appearance.zoom);
        assert!((zoom - 1.2).abs() < 1e-6);
        // The whole interface follows: the UI rem size (gpui-component font
        // size) and the editor body.
        assert_eq!(vcx.update(|_, cx| cx.theme().font_size), px(16. * 1.2));
        assert_eq!(vcx.update(|_, cx| display.read(cx).indicator()), Some(120));
        let saved =
            std::fs::read_to_string(dir.path().join("app").join("preferences.json")).unwrap();
        let (prefs, _) = sumi_config::load_preferences(&saved);
        assert!((prefs.appearance.zoom - 1.2).abs() < 1e-6, "persisted");
        // Shortcuts dispatch the same command.
        let primary = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        vcx.simulate_keystrokes(&format!("{primary}-shift-="));
        vcx.run_until_parked();
        let zoom = vcx.update(|_, cx| AppState::get(cx).prefs.appearance.zoom);
        assert!((zoom - 1.44).abs() < 1e-6);
        vcx.dispatch_action(Run("view.actual_size"));
        vcx.run_until_parked();
        let zoom = vcx.update(|_, cx| AppState::get(cx).prefs.appearance.zoom);
        assert!((zoom - 1.0).abs() < 1e-6);
        // The indicator hides 3 s after the last action.
        vcx.executor().advance_clock(super::INDICATOR_TIME);
        vcx.run_until_parked();
        assert_eq!(vcx.update(|_, cx| display.read(cx).indicator()), None);
    }

    #[gpui_kit::test]
    fn mode_commands_toggle_the_editor_and_menu_state(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let (view, vcx) = setup(dir.path(), cx);
        let editor = vcx.update(|_, cx| view.read(cx).editor_for_test());
        // F8 / F9 and the menu items dispatch the same commands.
        vcx.simulate_keystrokes("f8");
        vcx.simulate_keystrokes("f9");
        vcx.run_until_parked();
        let (focus, typewriter) = vcx.update(|_, cx| {
            (
                editor.read(cx).focus_mode(),
                editor.read(cx).typewriter_mode(),
            )
        });
        assert!(focus && typewriter);
        let state = vcx.update(|_, cx| view.read(cx).session_state(cx));
        assert!(state.focus_mode && state.typewriter_mode && !state.read_only);

        vcx.dispatch_action(Run("view.read_only"));
        vcx.run_until_parked();
        assert!(vcx.update(|_, cx| editor.read(cx).is_read_only()));
        vcx.update(|window, cx| editor.read(cx).focus_handle(cx).focus(window, cx));
        vcx.simulate_input("blocked");
        assert_eq!(vcx.update(|_, cx| view.read(cx).editor_text(cx)), "");
        vcx.dispatch_action(Run("view.read_only"));
        vcx.dispatch_action(Run("view.focus_mode"));
        vcx.run_until_parked();
        vcx.update(|window, cx| editor.read(cx).focus_handle(cx).focus(window, cx));
        vcx.simulate_input("ok");
        assert_eq!(vcx.update(|_, cx| view.read(cx).editor_text(cx)), "ok");
        assert!(!vcx.update(|_, cx| editor.read(cx).focus_mode()));
    }
}
