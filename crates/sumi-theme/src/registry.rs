//! Installed themes, user override loading and active-theme selection
//! (`docs/design/settings.md#themes-user-styles`,
//! `docs/design/interface.md#style-precedence`, `docs/design/interface.md#dark-mode`).

use crate::layer::{Diagnostic, DiagnosticKind, apply_layer, from_base, parse_layer, to_base};
use crate::schema::{Mode, Theme};
use std::io;
use std::path::Path;
use sumi_config::prefs::AppearancePrefs;
use sumi_config::{BUILTIN_THEMES, DEFAULT_THEME};

/// The five built-in theme files, in menu order (the IDs of
/// [`sumi_config::BUILTIN_THEMES`]): Clean, Midnight, Paper, Folio, Journal.
pub const BUNDLED_THEMES: &[(&str, &str)] = &[
    ("qingjian", include_str!("../themes/qingjian.json")),
    ("moye", include_str!("../themes/moye.json")),
    ("zhiye", include_str!("../themes/zhiye.json")),
    ("shujuan", include_str!("../themes/shujuan.json")),
    ("qingkan", include_str!("../themes/qingkan.json")),
];

/// Global user override file, applied to every theme.
pub const BASE_USER_FILE: &str = "base.user.json";

/// Suffix of a per-theme user override file (`<theme-id>.user.json`).
pub const USER_SUFFIX: &str = ".user.json";

/// File name of the user override file for theme `id`.
#[must_use]
pub fn user_file_name(id: &str) -> String {
    format!("{id}{USER_SUFFIX}")
}

/// A theme as listed in the "Themes" menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInfo {
    /// Theme ID (file stem of `themes/<theme-id>.json`).
    pub id: String,
    /// Display name from the theme file.
    pub name: String,
    /// Color scheme.
    pub mode: Mode,
    /// Bundled with the application.
    pub builtin: bool,
}

#[derive(Debug, Clone)]
struct Entry {
    info: ThemeInfo,
    theme: Theme,
}

/// A theme ready to use, with the problems found in its user overrides.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTheme {
    /// ID of the theme actually used (the default theme when the requested
    /// one is not installed).
    pub id: String,
    /// The effective theme: theme file → `base.user.json` → `<id>.user.json`.
    pub theme: Theme,
    /// Ignored files and tokens.
    pub diagnostics: Vec<Diagnostic>,
}

/// The installed themes: bundled themes followed by user themes.
#[derive(Debug, Clone)]
pub struct ThemeRegistry {
    entries: Vec<Entry>,
}

fn parse_bundled(text: &str) -> Option<Theme> {
    let value = sumi_config::parse_jsonc(text)?;
    let theme = serde_json::from_value::<Theme>(value).ok()?;
    theme.is_valid().then_some(theme)
}

/// Reads an optional file: `Ok(None)` when it does not exist.
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl ThemeRegistry {
    /// Only the bundled themes.
    #[must_use]
    pub fn builtin() -> Self {
        let entries = BUNDLED_THEMES
            .iter()
            .filter_map(|(id, text)| {
                let theme = parse_bundled(text)?;
                Some(Entry {
                    info: ThemeInfo {
                        id: (*id).to_owned(),
                        name: theme.name.clone(),
                        mode: theme.mode,
                        builtin: true,
                    },
                    theme,
                })
            })
            .collect();
        Self { entries }
    }

    /// Bundled themes plus every `themes/<theme-id>.json` in `themes_dir`
    /// (override files `*.user.json` are not themes). A missing directory is
    /// not an error.
    #[must_use]
    pub fn load_dir(themes_dir: &Path) -> (Self, Vec<Diagnostic>) {
        let mut registry = Self::builtin();
        let mut diagnostics = Vec::new();
        let Ok(dir) = std::fs::read_dir(themes_dir) else {
            return (registry, diagnostics);
        };
        let mut files: Vec<(String, std::path::PathBuf)> = dir
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json")?;
                if name.ends_with(USER_SUFFIX) || id.is_empty() || !e.path().is_file() {
                    return None;
                }
                Some((id.to_owned(), e.path()))
            })
            .collect();
        files.sort_by(|a, b| {
            a.0.to_lowercase()
                .cmp(&b.0.to_lowercase())
                .then(a.0.cmp(&b.0))
        });
        for (id, path) in files {
            match std::fs::read_to_string(&path) {
                Ok(text) => diagnostics.extend(registry.add_user_theme(&id, &text)),
                Err(_) => diagnostics.push(Diagnostic::new(
                    &format!("{id}.json"),
                    "",
                    DiagnosticKind::Unreadable,
                )),
            }
        }
        (registry, diagnostics)
    }

    /// Adds the user theme `id` from the text of `themes/<id>.json`.
    ///
    /// The file may be partial: it is layered onto the bundled default theme
    /// of the same `mode` (Midnight for `"dark"`, Clean otherwise), and its
    /// name defaults to the ID. IDs of built-in themes are reserved, and so is
    /// `base`, whose override file would be the global `base.user.json`.
    pub fn add_user_theme(&mut self, id: &str, text: &str) -> Vec<Diagnostic> {
        let source = format!("{id}.json");
        let mut diagnostics = Vec::new();
        if BUILTIN_THEMES.contains(&id) || id == "base" || self.contains(id) {
            diagnostics.push(Diagnostic::new(&source, "", DiagnosticKind::ReservedId));
            return diagnostics;
        }
        let Some(layer) = parse_layer(text, &source, &mut diagnostics) else {
            return diagnostics;
        };
        let dark = layer.get("mode").and_then(|m| m.as_str()) == Some("dark");
        let base_id = if dark { "moye" } else { DEFAULT_THEME };
        let Some(base_theme) = self.get(base_id).or_else(|| self.get(DEFAULT_THEME)) else {
            return diagnostics;
        };
        let mut base = to_base(base_theme);
        base["name"] = id.into();
        apply_layer(&mut base, &layer, &source, true, &mut diagnostics);
        let theme = from_base(base, base_theme);
        self.entries.push(Entry {
            info: ThemeInfo {
                id: id.to_owned(),
                name: theme.name.clone(),
                mode: theme.mode,
                builtin: false,
            },
            theme,
        });
        diagnostics
    }

    /// Installed themes in menu order: built-in first, then user themes by ID.
    pub fn list(&self) -> impl Iterator<Item = &ThemeInfo> {
        self.entries.iter().map(|e| &e.info)
    }

    /// Whether theme `id` is installed.
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.entries.iter().any(|e| e.info.id == id)
    }

    /// Theme `id` without user overrides.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Theme> {
        self.entries
            .iter()
            .find(|e| e.info.id == id)
            .map(|e| &e.theme)
    }

    fn id_of<'s>(&'s self, id: &str) -> Option<&'s str> {
        self.entries
            .iter()
            .find(|e| e.info.id == id)
            .map(|e| e.info.id.as_str())
    }

    /// The theme ID to use for the system appearance
    /// (`docs/design/interface.md#dark-mode`): the dark-mode theme when
    /// "Use separate theme in dark mode" is on and the system is dark,
    /// otherwise the selected theme. A theme that is not installed falls back
    /// to the selected theme, then to the default theme.
    #[must_use]
    pub fn select<'s>(&'s self, appearance: &AppearancePrefs, system_dark: bool) -> &'s str {
        self.id_of(appearance.theme_for(system_dark))
            .or_else(|| self.id_of(&appearance.theme))
            .unwrap_or(DEFAULT_THEME)
    }

    /// Resolves theme `id` with the text of the user override files
    /// `base.user.json` and `<id>.user.json` (`None` when absent), applied in
    /// that order. An unknown ID resolves the default theme instead.
    #[must_use]
    pub fn resolve(
        &self,
        id: &str,
        base_user: Option<&str>,
        theme_user: Option<&str>,
    ) -> ResolvedTheme {
        self.resolve_with(id, |file| {
            Ok(if file == BASE_USER_FILE {
                base_user
            } else {
                theme_user
            }
            .map(str::to_owned))
        })
    }

    /// Resolves theme `id`, reading its user override files from `themes_dir`.
    #[must_use]
    pub fn load(&self, themes_dir: &Path, id: &str) -> ResolvedTheme {
        self.resolve_with(id, |file| read_optional(&themes_dir.join(file)))
    }

    fn resolve_with(
        &self,
        id: &str,
        read: impl Fn(&str) -> io::Result<Option<String>>,
    ) -> ResolvedTheme {
        let mut diagnostics = Vec::new();
        let (id, theme) = match self.entries.iter().find(|e| e.info.id == id) {
            Some(e) => (e.info.id.clone(), e.theme.clone()),
            None => {
                diagnostics.push(Diagnostic::new(id, "", DiagnosticKind::ThemeNotFound));
                match self.entries.iter().find(|e| e.info.id == DEFAULT_THEME) {
                    Some(e) => (e.info.id.clone(), e.theme.clone()),
                    None => {
                        return ResolvedTheme {
                            id: id.to_owned(),
                            theme: minimal_theme(),
                            diagnostics,
                        };
                    }
                }
            }
        };
        let mut base = to_base(&theme);
        let theme_file = user_file_name(&id);
        for file in [BASE_USER_FILE, theme_file.as_str()] {
            let text = read(file).unwrap_or_else(|_| {
                diagnostics.push(Diagnostic::new(file, "", DiagnosticKind::Unreadable));
                None
            });
            if let Some(text) = text
                && let Some(layer) = parse_layer(&text, file, &mut diagnostics)
            {
                apply_layer(&mut base, &layer, file, false, &mut diagnostics);
            }
        }
        ResolvedTheme {
            theme: from_base(base, &theme),
            id,
            diagnostics,
        }
    }
}

impl Default for ThemeRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

/// Last-resort theme if the bundled default theme cannot be parsed (guarded by
/// tests; never expected at run time).
fn minimal_theme() -> Theme {
    use crate::color::Color;
    use crate::schema::{
        Blocks, BodyAlign, Colors, Diagram, Fonts, Heading, HeadingAlign, HeadingDivider, Headings,
        Layout, Length, MermaidTheme, SequenceTheme, Typography,
    };
    let black = Color::rgb(0, 0, 0);
    let white = Color::rgb(255, 255, 255);
    let gray = Color::rgb(0x80, 0x80, 0x80);
    let h = |size| Heading {
        size,
        weight: 700,
        align: HeadingAlign::Left,
        italic: false,
        divider: HeadingDivider::None,
    };
    Theme {
        name: DEFAULT_THEME.to_owned(),
        mode: Mode::Light,
        colors: Colors {
            background: white,
            foreground: black,
            muted_foreground: gray,
            border: gray,
            link: Color::rgb(0, 0, 0xee),
            primary_background: Color::rgb(0, 0, 0xee),
            primary_foreground: white,
            sidebar_background: white,
            sidebar_foreground: black,
            list_active_background: Color::rgb(0xe0, 0xe0, 0xe0),
            list_active_border: gray,
            list_hover_background: Color::rgb(0xf0, 0xf0, 0xf0),
            markup_foreground: gray,
            selection_background: Color::rgb(0xb5, 0xd6, 0xfc),
            code_background: Color::rgb(0xf5, 0xf5, 0xf5),
            danger_background: Color::rgb(0xcc, 0, 0),
            warning_background: Color::rgb(0xcc, 0x88, 0),
            success_background: Color::rgb(0, 0x88, 0),
            focus_blur_text: None,
        },
        fonts: Fonts {
            body: vec!["Arial".into()],
            heading: None,
            monospace: vec!["Courier New".into()],
        },
        typography: Typography {
            root_font_size: 16.0,
            line_height: 1.6,
            code_font_size: 0.9,
            body_align: BodyAlign::Left,
            root_font_size_breakpoints: Vec::new(),
            headings: Headings {
                h1: h(2.0),
                h2: h(1.5),
                h3: h(1.25),
                h4: h(1.0),
                h5: h(1.0),
                h6: h(1.0),
            },
        },
        layout: Layout {
            body_max_width: Length::Px(860.0),
            body_max_width_breakpoints: Vec::new(),
            sidebar_width: 270.0,
            sidebar_narrow_width: 240.0,
        },
        blocks: Blocks {
            blockquote_rule_width: 4.0,
            blockquote_italic: false,
            code_block_padding: 8.0,
            table_grid_width: 1.0,
            hr_thickness: 1.0,
        },
        diagram: Diagram {
            mermaid_theme: MermaidTheme::Default,
            mermaid_sequence_numbers: false,
            mermaid_flowchart_curve: "basis".into(),
            mermaid_gantt: std::collections::BTreeMap::new(),
            sequence_theme: SequenceTheme::Simple,
        },
    }
}
