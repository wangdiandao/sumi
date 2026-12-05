//! Sumi: a Markdown editor with Live Preview.
//!
//! Composition root (`docs/architecture.md#ui-architecture`): bootstrap,
//! command registry, window shell and feature slices.

#![windows_subsystem = "windows"]

#[allow(unused_extern_crates)] // lets GPUI derive macros resolve `gpui::` through the Kit
extern crate gpui_kit as gpui;

rust_i18n::i18n!("locales", fallback = "en-US");

mod bootstrap;
mod commands;
mod containers;
mod features;
mod session;
mod settings;
mod shell;
mod theme;

fn main() -> std::process::ExitCode {
    bootstrap::run()
}
