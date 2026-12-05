//! The welcome page (`docs/design/product.md#welcome-page`, A15): shown on
//! the first launch and from "Help → Welcome…"; it chooses the interface
//! language, which takes effect after restart
//! (`docs/design/quality.md#internationalization`).

use crate::shell::state::AppState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;

/// Interface languages offered: the Preferences value and its label
/// (language names are shown in their own language). `system` follows the
/// system language.
pub const LANGUAGES: &[(&str, &str)] =
    &[("system", ""), ("en-US", "English"), ("zh-CN", "简体中文")];

/// Index in [`LANGUAGES`] of a stored language preference; unknown or
/// empty values select "Follow System".
#[must_use]
pub fn language_index(language: &str) -> usize {
    LANGUAGES
        .iter()
        .position(|(id, _)| id.eq_ignore_ascii_case(language))
        .unwrap_or(0)
}

/// Remembers the open welcome window so "Welcome…" focuses it.
#[derive(Default)]
struct WelcomeWindow(Option<AnyWindowHandle>);

impl Global for WelcomeWindow {}

/// Opens the welcome page, or focuses it when it is already open.
pub fn open(cx: &mut App) {
    if let Some(handle) = cx.try_global::<WelcomeWindow>().and_then(|w| w.0)
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("welcome.window_title").to_string().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(520.), px(420.)),
            cx,
        ))),
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    if let Ok((handle, _)) = gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Welcome::new()))
    {
        cx.set_global(WelcomeWindow(Some(handle)));
    }
}

/// The welcome page view.
pub struct Welcome {
    selected: usize,
}

impl Welcome {
    /// A page showing the stored language choice.
    fn new() -> Self {
        Self { selected: 0 }
    }

    /// Stores the language choice in Preferences.
    pub fn choose(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        let Some((id, _)) = LANGUAGES.get(index) else {
            return;
        };
        self.selected = index;
        cx.update_global::<AppState, _>(|s, _| s.prefs.general.language = (*id).to_owned());
        super::save_preferences(cx);
        cx.notify();
    }
}

impl Render for Welcome {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        if cx.has_global::<AppState>() {
            self.selected = language_index(&AppState::get(cx).prefs.general.language);
        }
        let muted = cx.theme().muted_foreground;
        let radios = LANGUAGES.iter().map(|(id, name)| {
            let label = if *id == "system" {
                t!("welcome.language_system").to_string()
            } else {
                (*name).to_owned()
            };
            Radio::new(SharedString::from(format!("welcome-lang-{id}"))).label(label)
        });
        let this = cx.entity().downgrade();
        v_flex()
            .id("welcome")
            .size_full()
            .p_6()
            .gap_4()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_2xl().child(t!("welcome.title").to_string()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(t!("welcome.subtitle").to_string()),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().child(t!("welcome.language").to_string()))
                    .child(
                        RadioGroup::vertical("welcome-language")
                            .children(radios)
                            .selected_index(Some(self.selected))
                            .on_click(move |ix, _, cx| {
                                let ix = *ix;
                                let _ = this.update(cx, |page, cx| page.choose(ix, cx));
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("welcome.restart_hint").to_string()),
                    ),
            )
            .child(div().flex_1())
            .child(
                h_flex().justify_end().child(
                    Button::new("welcome-start")
                        .primary()
                        .label(t!("welcome.start").to_string())
                        .on_click(|_, window, _| window.remove_window()),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{LANGUAGES, Welcome, language_index};
    use crate::shell::state::AppState;
    use gpui_kit::{AppContext as _, TestAppContext};

    #[test]
    fn stored_language_maps_to_an_option() {
        assert_eq!(language_index("system"), 0);
        assert_eq!(language_index(""), 0);
        assert_eq!(language_index("fr-FR"), 0, "no pack: follow system");
        assert_eq!(LANGUAGES[language_index("zh-CN")].0, "zh-CN");
        assert_eq!(LANGUAGES[language_index("en-us")].0, "en-US");
    }

    #[gpui_kit::test]
    fn choosing_a_language_updates_preferences(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let dirs = sumi_config::AppDirs::at(dir.path());
        cx.update(|cx| {
            cx.set_global(AppState::new(
                sumi_config::Preferences::default(),
                Some(dirs.clone()),
                sumi_theme::ThemeRegistry::builtin(),
                sumi_workspace::RecentItems::default(),
                sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
                None,
            ));
        });
        let page = cx.new(|_| Welcome::new());
        page.update(cx, |p, cx| p.choose(2, cx));
        let lang = cx.read(|cx| AppState::get(cx).prefs.general.language.clone());
        assert_eq!(lang, "zh-CN");
        let saved = std::fs::read_to_string(dirs.preferences()).unwrap();
        let (prefs, _) = sumi_config::load_preferences(&saved);
        assert_eq!(prefs.general.language, "zh-CN");
        // Out-of-range choices are ignored.
        page.update(cx, |p, cx| p.choose(99, cx));
        assert_eq!(
            cx.read(|cx| AppState::get(cx).prefs.general.language.clone()),
            "zh-CN"
        );
    }
}
