//! The Help menu (`docs/design/product.md#help-about`,
//! `docs/design/settings.md#menu-structure-windows-linux`): bundled Markdown
//! help documents opened inside Sumi, project links opened in the browser,
//! About, and the entries of the welcome page and update checks.

use crate::features::welcome;
use crate::shell::state::AppState;
use gpui_kit::*;
use rust_i18n::t;
use std::path::{Path, PathBuf};
use sumi_net::CheckTrigger;

/// The project repository ("Project Website", "Source Repository").
pub const REPOSITORY_URL: &str = "https://github.com/wangdiandao/sumi";
/// The issue tracker ("Feedback").
pub const ISSUES_URL: &str = "https://github.com/wangdiandao/sumi/issues";

/// A bundled help document in each interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelpDoc {
    /// Command ID.
    pub command: &'static str,
    /// File name stem (English).
    pub stem: &'static str,
    /// English content.
    pub en: &'static str,
    /// Simplified Chinese content (`None`: the English text is used).
    pub zh: Option<&'static str>,
}

const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

/// The bundled help documents, in Help menu order.
pub const DOCS: &[HelpDoc] = &[
    HelpDoc {
        command: "help.quick_start",
        stem: "quick-start",
        en: include_str!("../../help/en-US/quick-start.md"),
        zh: Some(include_str!("../../help/zh-CN/quick-start.md")),
    },
    HelpDoc {
        command: "help.markdown_reference",
        stem: "markdown-reference",
        en: include_str!("../../help/en-US/markdown-reference.md"),
        zh: Some(include_str!("../../help/zh-CN/markdown-reference.md")),
    },
    HelpDoc {
        command: "help.pandoc",
        stem: "pandoc",
        en: include_str!("../../help/en-US/pandoc.md"),
        zh: Some(include_str!("../../help/zh-CN/pandoc.md")),
    },
    HelpDoc {
        command: "help.custom_themes",
        stem: "custom-themes",
        en: include_str!("../../help/en-US/custom-themes.md"),
        zh: Some(include_str!("../../help/zh-CN/custom-themes.md")),
    },
    HelpDoc {
        command: "help.images",
        stem: "images",
        en: include_str!("../../help/en-US/images.md"),
        zh: Some(include_str!("../../help/zh-CN/images.md")),
    },
    HelpDoc {
        command: "help.recovery",
        stem: "recovery",
        en: include_str!("../../help/en-US/recovery.md"),
        zh: Some(include_str!("../../help/zh-CN/recovery.md")),
    },
    HelpDoc {
        command: "help.credits",
        stem: "credits",
        en: include_str!("../../help/en-US/credits.md"),
        zh: Some(include_str!("../../help/zh-CN/credits.md")),
    },
    HelpDoc {
        command: "help.changelog",
        stem: "changelog",
        en: CHANGELOG,
        zh: None,
    },
    // "What's New…" shows the change log of this version line.
    HelpDoc {
        command: "help.whats_new",
        stem: "changelog",
        en: CHANGELOG,
        zh: None,
    },
];

/// The help document of a command.
#[must_use]
pub fn doc_for(command: &str) -> Option<&'static HelpDoc> {
    DOCS.iter().find(|d| d.command == command)
}

impl HelpDoc {
    /// Content for a UI locale.
    #[must_use]
    pub fn content(&self, locale: &str) -> &'static str {
        match self.zh {
            Some(zh) if locale.starts_with("zh") => zh,
            _ => self.en,
        }
    }

    /// The file the document is opened from: `<help dir>/<locale>/<stem>.md`.
    #[must_use]
    pub fn path(&self, help_dir: &Path, locale: &str) -> PathBuf {
        let lang = if self.zh.is_some() && locale.starts_with("zh") {
            "zh-CN"
        } else {
            "en-US"
        };
        help_dir.join(lang).join(format!("{}.md", self.stem))
    }

    /// Writes the bundled content to its file unless it is already there.
    pub fn materialize(&self, help_dir: &Path, locale: &str) -> std::io::Result<PathBuf> {
        let path = self.path(help_dir, locale);
        let content = self.content(locale);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(content) {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, content)?;
        }
        Ok(path)
    }
}

/// Where help documents are written for opening: `help` in the user data
/// directory, or the system temporary directory without one.
fn help_dir(cx: &App) -> PathBuf {
    AppState::get(cx).dirs.as_ref().map_or_else(
        || std::env::temp_dir().join("sumi-help"),
        |d| d.root().join("help"),
    )
}

/// Runs a `help.*` command from the window `window`.
pub fn run(id: &str, window: &mut Window, cx: &mut App) {
    match id {
        "help.check_updates" => welcome::updates::check(CheckTrigger::Manual, cx),
        "help.welcome" => cx.defer(welcome::page::open),
        "help.website" | "help.repository" => cx.open_url(REPOSITORY_URL),
        "help.feedback" => cx.open_url(ISSUES_URL),
        "help.about" => about(window, cx),
        _ => {
            if let Some(doc) = doc_for(id) {
                open_doc(doc, window, cx);
            }
        }
    }
}

fn open_doc(doc: &'static HelpDoc, window: &mut Window, cx: &mut App) {
    let locale = rust_i18n::locale().to_string();
    let dir = help_dir(cx);
    let path = doc.path(&dir, &locale);
    // A copy already open in a window is focused, never rewritten under it.
    let open = crate::bootstrap::window_with_path(&path, cx).is_some();
    let result = if open {
        Ok(path)
    } else {
        doc.materialize(&dir, &locale)
    };
    match result {
        Ok(path) => {
            let me = window.window_handle();
            cx.defer(move |cx| crate::bootstrap::open_path(&path, Some(me), cx));
        }
        Err(err) => {
            let ok = t!("dialog.ok").to_string();
            drop(window.prompt(
                PromptLevel::Critical,
                &t!("help.open_failed"),
                Some(&err.to_string()),
                &[ok.as_str()],
                cx,
            ));
        }
    }
}

/// "About": version, copyright and license.
fn about(window: &mut Window, cx: &mut App) {
    let ok = t!("dialog.ok").to_string();
    let title = t!("about.title", version = env!("CARGO_PKG_VERSION")).to_string();
    let detail = t!("about.detail").to_string();
    drop(window.prompt(PromptLevel::Info, &title, Some(&detail), &[ok.as_str()], cx));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{DOCS, doc_for};

    #[test]
    fn every_help_document_is_bundled_and_localized() {
        for doc in DOCS {
            assert!(doc.en.starts_with('#'), "{}", doc.command);
            if let Some(zh) = doc.zh {
                assert!(zh.starts_with('#'), "{}", doc.command);
                assert_ne!(zh, doc.en, "{}", doc.command);
            }
            assert!(
                sumi_config::DEFAULT_BINDINGS
                    .iter()
                    .any(|b| b.command == doc.command),
                "{} is a registered command",
                doc.command
            );
        }
        assert!(
            doc_for("help.changelog")
                .unwrap()
                .en
                .contains("## Unreleased")
        );
    }

    #[test]
    fn documents_are_written_once_per_language() {
        let dir = tempfile::tempdir().unwrap();
        let doc = doc_for("help.quick_start").unwrap();
        let zh = doc.materialize(dir.path(), "zh-CN").unwrap();
        assert!(zh.ends_with("zh-CN/quick-start.md"));
        assert_eq!(std::fs::read_to_string(&zh).unwrap(), doc.zh.unwrap());
        let en = doc.materialize(dir.path(), "en-US").unwrap();
        assert!(en.ends_with("en-US/quick-start.md"));
        // A modified copy is restored to the bundled text on the next open.
        std::fs::write(&en, "edited").unwrap();
        doc.materialize(dir.path(), "en-US").unwrap();
        assert_eq!(std::fs::read_to_string(&en).unwrap(), doc.en);
        // Documents without a translation use the English file.
        let log = doc_for("help.changelog").unwrap();
        assert!(
            log.path(dir.path(), "zh-CN")
                .ends_with("en-US/changelog.md")
        );
    }
}
