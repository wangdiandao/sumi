//! Applying changed Preferences to the parts of the open windows that only
//! show them: theme, toolbar, exit buttons, outline, file tree and menus.

use crate::shell::state::AppState;
use gpui_kit::App;
use sumi_config::Preferences;

/// Applies the differences between `before` and `after`.
pub fn apply(before: &Preferences, after: &Preferences, cx: &mut App) {
    let theme = |p: &Preferences| {
        let a = &p.appearance;
        (a.theme.clone(), a.separate_dark_theme, a.dark_theme.clone())
    };
    if theme(before) != theme(after) {
        crate::bootstrap::apply_current_theme(cx);
    }
    let files = |p: &Preferences| {
        let f = &p.file;
        (
            f.show_hidden_files,
            f.file_tree_mode,
            f.file_library_mode,
            f.custom_globs.clone(),
        )
    };
    let refresh_files = files(before) != files(after);
    let keep_center = before.editor.typewriter_keep_center != after.editor.typewriter_keep_center;
    if refresh_files || keep_center {
        for (_, view) in AppState::get(cx).windows.clone() {
            view.update(cx, |v, cx| {
                if refresh_files {
                    v.refresh_workspace(cx);
                }
                if keep_center {
                    v.refresh_display_modes(cx);
                }
            })
            .ok();
        }
    }
    let menu = |p: &Preferences| (p.appearance.show_toolbar, p.general.debug, p.export.clone());
    if menu(before) != menu(after) {
        crate::bootstrap::refresh_menus(cx);
    }
    // The rest is read while drawing.
    cx.refresh_windows();
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
