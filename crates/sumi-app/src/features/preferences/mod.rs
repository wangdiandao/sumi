//! Preferences window (`docs/design/settings.md#preferences-window`,
//! `#settings-each-group-interface-order`; A15).
//!
//! One window per application, built from the gpui-component `setting`
//! components: group navigation with a search box on the left, the form of
//! the current group on the right. Every field reads and writes the
//! application [`Preferences`]; a change is saved to the preferences file at
//! once and applied to the open windows where the application supports it.
//! Unmet dependencies disable a field rather than removing it
//! (`docs/design/interface.md#field-order-each-preferences-group`).

mod export;
mod pages;
mod text_field;

use crate::shell::state::AppState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::setting::{SelectIndex, Settings, SettingsState};
use gpui_kit::*;
use rust_i18n::t;
use sumi_config::Preferences;

pub(crate) use pages::{Page, build_pages};

/// The open Preferences window, if any.
struct OpenPreferences(Option<(AnyWindowHandle, WeakEntity<PreferencesWindow>)>);

impl Global for OpenPreferences {}

/// "File → Preferences…": opens the Preferences window, or activates it
/// when it is already open.
pub fn open(cx: &mut App) {
    if let Some((handle, _)) = cx.try_global::<OpenPreferences>().and_then(|g| g.0.clone())
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("prefs.title").to_string().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1080.), px(720.)),
            cx,
        ))),
        window_min_size: Some(size(px(480.), px(360.))),
        ..Default::default()
    };
    if let Ok((handle, view)) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| PreferencesWindow::new(window, cx))
    }) {
        cx.set_global(OpenPreferences(Some((handle, view.downgrade()))));
    }
}

/// "File → Export → Export Settings…": the Preferences window on its Export
/// page.
pub fn open_export(cx: &mut App) {
    open(cx);
    if let Some((handle, view)) = cx.try_global::<OpenPreferences>().and_then(|g| g.0.clone()) {
        let _ = handle.update(cx, |_, window, cx| {
            view.update(cx, |v, cx| v.show_page("export", window, cx))
                .ok();
        });
    }
}

/// Changes the Preferences, saves them to the preferences file and applies
/// the change to the open windows. This is the single write path of every
/// Preferences field.
pub fn update(cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    let (before, after) = cx.update_global::<AppState, _>(|s, _| {
        let before = s.prefs.clone();
        change(&mut s.prefs);
        let mut diagnostics = Vec::new();
        s.prefs.normalize(&mut diagnostics);
        if s.prefs != before {
            s.save_preferences();
        }
        (before, s.prefs.clone())
    });
    if before != after {
        apply_live(&before, &after, cx);
    }
}

/// Applies what takes effect without a restart. The interface language and
/// window style wait for one.
fn apply_live(before: &Preferences, after: &Preferences, cx: &mut App) {
    crate::shell::live::apply(before, after, cx);
    if sumi_config::zoom::percent(before.appearance.zoom)
        != sumi_config::zoom::percent(after.appearance.zoom)
    {
        cx.defer(crate::features::display::apply_zoom);
    }
    let edit = crate::settings::edit_settings(before) != crate::settings::edit_settings(after);
    let status_bar = (before.appearance.show_status_bar != after.appearance.show_status_bar)
        .then_some(after.appearance.show_status_bar);
    if !edit && status_bar.is_none() {
        return;
    }
    let windows = AppState::get(cx).windows.clone();
    for (handle, view) in windows {
        if let Some(view) = view.upgrade() {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.apply_preferences(status_bar, window, cx));
            });
        }
    }
}

/// The Preferences window view.
pub struct PreferencesWindow {
    state: Entity<SettingsState>,
    /// Installed spelling dictionaries (tag, name), read when the window opens.
    dictionaries: Vec<(String, String)>,
    _observe: Subscription,
}

impl PreferencesWindow {
    /// Creates the view.
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let state = cx.new(|cx| SettingsState::new(window, cx));
        let dictionaries = AppState::get(cx)
            .dirs
            .as_ref()
            .map(sumi_spell::DictionaryStore::new)
            .map_or_else(
                || {
                    sumi_spell::BUNDLED_TAGS
                        .iter()
                        .filter_map(|t| sumi_spell::LanguageTag::parse(t))
                        .collect::<Vec<_>>()
                },
                |store| store.installed().into_iter().map(|d| d.tag).collect(),
            )
            .into_iter()
            .map(|tag| {
                let name = sumi_spell::catalog_entry(&tag)
                    .map_or_else(|| tag.to_string(), |e| e.name().to_owned());
                (tag.to_string(), name)
            })
            .collect();
        let observe = cx.observe_global::<AppState>(|_, cx| cx.notify());
        Self {
            state,
            dictionaries,
            _observe: observe,
        }
    }

    /// Navigates to the page with this key.
    fn show_page(&mut self, key: &str, window: &Window, cx: &mut Context<'_, Self>) {
        if let Some(page_ix) = self.pages(window, cx).iter().position(|p| p.key == key) {
            let index = SelectIndex {
                page_ix,
                group_ix: None,
            };
            self.state
                .update(cx, |s, cx| s.set_selected_index(index, cx));
        }
    }

    /// The pages for the current Preferences and window width.
    pub(crate) fn pages(&self, window: &Window, cx: &App) -> Vec<Page> {
        let width = f32::from(window.viewport_size().width);
        // Labels move above the controls at 1040 px and below
        // (`docs/design/interface.md#responsive-breakpoints`).
        build_pages(&self.dictionaries, width <= 1040., cx)
    }
}

impl Render for PreferencesWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let sidebar = if width <= 760. {
            160.
        } else if width <= 800. {
            200.
        } else {
            240.
        };
        let pages = self.pages(window, cx);
        div()
            .id("preferences")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                Settings::new("preferences-settings")
                    .sidebar_width(px(sidebar))
                    .state(&self.state)
                    .pages(pages.into_iter().map(Page::into_setting_page)),
            )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::PreferencesWindow;
    use crate::shell::state::AppState;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use sumi_config::AppDirs;

    fn state(dirs: Option<AppDirs>) -> AppState {
        AppState::new(
            sumi_config::Preferences::default(),
            dirs,
            sumi_theme::ThemeRegistry::builtin(),
            sumi_workspace::RecentItems::default(),
            sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
            None,
        )
    }

    fn page_keys(
        view: &gpui_kit::Entity<PreferencesWindow>,
        vcx: &mut VisualTestContext,
    ) -> Vec<(&'static str, Vec<&'static str>)> {
        vcx.update(|window, cx| {
            view.read(cx)
                .pages(window, cx)
                .iter()
                .map(|p| (p.key, p.groups.iter().map(|g| g.key).collect()))
                .collect()
        })
    }

    fn item_disabled(
        view: &gpui_kit::Entity<PreferencesWindow>,
        key: &str,
        vcx: &mut VisualTestContext,
    ) -> bool {
        vcx.update(|window, cx| {
            let pages = view.read(cx).pages(window, cx);
            let item = pages
                .iter()
                .flat_map(|p| &p.groups)
                .flat_map(|g| &g.items)
                .find(|i| i.key == key)
                .unwrap();
            match &item.item {
                gpui_kit::component::setting::SettingItem::Item { disabled, .. }
                | gpui_kit::component::setting::SettingItem::Element { disabled, .. } => *disabled,
            }
        })
    }

    fn set_bool(
        view: &gpui_kit::Entity<PreferencesWindow>,
        key: &str,
        value: bool,
        vcx: &mut VisualTestContext,
    ) {
        vcx.update(|window, cx| {
            let pages = view.read(cx).pages(window, cx);
            let set = pages
                .iter()
                .flat_map(|p| &p.groups)
                .flat_map(|g| &g.items)
                .find(|i| i.key == key)
                .and_then(|i| i.set_bool.clone())
                .unwrap();
            set(value, cx);
        });
    }

    #[gpui_kit::test]
    fn window_builds_every_group_in_interface_order(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_global(state(None)));
        let (view, vcx) = cx.add_window_view(PreferencesWindow::new);
        vcx.run_until_parked();
        let pages = page_keys(&view, vcx);
        let order: Vec<_> = pages.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            order,
            [
                "files",
                "editor",
                "image",
                "markdown",
                "export",
                "appearance",
                "general"
            ]
        );
        assert_eq!(
            pages[0].1,
            [
                "files.startup",
                "files.outline",
                "files.new_file",
                "files.save",
                "files.recent",
                "files.drop",
                "files.tree"
            ]
        );
        assert!(pages.iter().all(|(_, groups)| !groups.is_empty()));
        // The whole window draws.
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui_kit::test]
    fn toggling_a_field_updates_and_saves_the_preferences(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::at(dir.path());
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_global(state(Some(dirs.clone()))));
        let (view, vcx) = cx.add_window_view(PreferencesWindow::new);
        set_bool(&view, "markdown.inline_math", true, vcx);
        vcx.run_until_parked();
        assert!(vcx.update(|_, cx| AppState::get(cx).prefs.markdown.inline_math));
        let saved = std::fs::read_to_string(dirs.preferences()).unwrap();
        let (prefs, _) = sumi_config::load_preferences(&saved);
        assert!(prefs.markdown.inline_math);
    }

    #[gpui_kit::test]
    fn dependent_fields_are_disabled_not_removed(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_global(state(None)));
        let (view, vcx) = cx.add_window_view(PreferencesWindow::new);
        // "Add ./ to relative paths" depends on "Prefer relative paths".
        assert!(item_disabled(&view, "image.add_dot_slash", vcx));
        set_bool(&view, "image.prefer_relative", true, vcx);
        assert!(!item_disabled(&view, "image.add_dot_slash", vcx));
        // Auto save turns "save when switching files" on and disables it.
        assert!(!item_disabled(&view, "files.save_on_switch", vcx));
        set_bool(&view, "files.auto_save", true, vcx);
        assert!(item_disabled(&view, "files.save_on_switch", vcx));
    }
}
