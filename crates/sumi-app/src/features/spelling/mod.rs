//! Spell checking (`docs/design/settings.md#spell-checking-dictionaries`):
//! the application-wide dictionaries ([`service`]), what each window checks
//! with ([`session`]), the language panel ([`panel`]), the context menu items
//! ([`menu`]) and how a window shows them ([`window`]). Finding misspelled words is up to the editor.

pub mod menu;
pub mod panel;
pub mod service;
pub mod session;
pub mod window;

#[cfg(test)]
mod tests;

use gpui_kit::App;
use rust_i18n::t;
use std::sync::Arc;
use sumi_spell::LanguageTag;

/// Installs the dictionaries with production networking. Nothing is
/// requested until the user selects a language to download.
pub fn start(cx: &mut App) {
    service::install(Arc::new(sumi_net::UreqTransport::new()), cx);
}

/// Localized name of a dictionary language.
pub fn language_name(tag: &LanguageTag) -> String {
    if sumi_spell::catalog_entry(tag).is_none() {
        return tag.to_string();
    }
    t!(format!("spell.lang.{tag}")).to_string()
}
