//! Welcome page and updates (`docs/design/product.md#welcome-updates-help`):
//! the first-launch welcome page that chooses the interface language
//! ("Help → Welcome…" reopens it), and update checks against the project's
//! GitHub Releases with the update window (A13, A15).

pub mod page;
pub mod updates;

use crate::shell::state::AppState;
use gpui_kit::App;

/// Writes the current Preferences to disk (best effort, like the theme
/// choice); the in-memory state is already authoritative.
fn save_preferences(cx: &App) {
    let state = AppState::get(cx);
    if let Some(dirs) = &state.dirs
        && std::fs::create_dir_all(dirs.root()).is_ok()
    {
        let _ = std::fs::write(
            dirs.preferences(),
            sumi_config::save_preferences(&state.prefs),
        );
    }
}
