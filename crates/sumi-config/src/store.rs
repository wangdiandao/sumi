//! Reading settings files: tolerant, normalizing, never failing the app
//! (`docs/design/document.md#settings-storage-migration`).

use crate::prefs::Preferences;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Current preferences schema version.
pub const SCHEMA_VERSION: u32 = 1;

/// Parses JSON-with-comments; returns `None` for unparseable input.
#[must_use]
pub fn parse_jsonc(text: &str) -> Option<Value> {
    if text.trim().is_empty() {
        return Some(Value::Object(Map::new()));
    }
    jsonc_parser::parse_to_serde_value::<Value>(text, &jsonc_parser::ParseOptions::default()).ok()
}

/// Loads preferences, keeping every valid user value and reporting the keys
/// that were invalid and replaced by defaults.
#[must_use]
pub fn load_preferences(text: &str) -> (Preferences, Vec<String>) {
    let mut diagnostics = Vec::new();
    let Some(user) = parse_jsonc(text) else {
        diagnostics.push("preferences.unparseable".into());
        let mut p = Preferences {
            version: SCHEMA_VERSION,
            ..Preferences::default()
        };
        p.normalize(&mut diagnostics);
        return (p, diagnostics);
    };
    let user = crate::migrate::migrate(user);
    let defaults = serde_json::to_value(Preferences::default()).unwrap_or(Value::Null);
    let mut result = defaults.clone();
    if let (Value::Object(user), Value::Object(_)) = (&user, &defaults) {
        for (group, value) in user {
            match (defaults.get(group), value) {
                (Some(Value::Object(dg)), Value::Object(fields)) => {
                    for (field, v) in fields {
                        if !dg.contains_key(field) {
                            diagnostics.push(format!("{group}.{field}"));
                            continue;
                        }
                        let mut candidate = result.clone();
                        candidate[group][field] = v.clone();
                        if serde_json::from_value::<Preferences>(candidate.clone()).is_ok() {
                            result = candidate;
                        } else {
                            diagnostics.push(format!("{group}.{field}"));
                        }
                    }
                }
                (Some(_), v) => {
                    let mut candidate = result.clone();
                    candidate[group] = v.clone();
                    if serde_json::from_value::<Preferences>(candidate.clone()).is_ok() {
                        result = candidate;
                    } else {
                        diagnostics.push(group.clone());
                    }
                }
                (None, _) => diagnostics.push(group.clone()),
            }
        }
    }
    let mut prefs: Preferences = serde_json::from_value(result).unwrap_or_default();
    prefs.version = SCHEMA_VERSION;
    prefs.normalize(&mut diagnostics);
    (prefs, diagnostics)
}

/// Serializes preferences as pretty JSON.
#[must_use]
pub fn save_preferences(prefs: &Preferences) -> String {
    serde_json::to_string_pretty(prefs).unwrap_or_else(|_| "{}".into())
}

/// One right-click search engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchService {
    /// Menu label.
    pub name: String,
    /// URL template; `%s` is replaced by the URL-encoded selection.
    pub url: String,
}

/// Default body font family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FontFamily {
    /// Theme standard.
    #[default]
    Standard,
    /// Serif.
    Serif,
    /// Sans serif.
    SansSerif,
    /// Monospace.
    Monospace,
}

/// Advanced configuration `conf/conf.user.json` (restart required).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedConfig {
    /// `defaultFontFamily`.
    pub default_font_family: FontFamily,
    /// `autoHideMenuBar` (classic window style).
    pub auto_hide_menu_bar: bool,
    /// `searchService`.
    pub search_service: Vec<SearchService>,
    /// `keyBinding`: English menu label → accelerator.
    pub key_binding: BTreeMap<String, String>,
    /// `monocolorEmoji` (Windows only).
    pub monocolor_emoji: bool,
    /// `maxFetchCountOnFileList`.
    pub max_fetch_count_on_file_list: u32,
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            default_font_family: FontFamily::Standard,
            auto_hide_menu_bar: false,
            search_service: vec![SearchService {
                name: "Search with Google".into(),
                url: "https://google.com/search?q=%s".into(),
            }],
            key_binding: BTreeMap::new(),
            monocolor_emoji: false,
            max_fetch_count_on_file_list: 500,
        }
    }
}

/// Template shipped as `conf.default.json` and written on "Reset Advanced Settings".
pub const CONF_DEFAULT_JSON: &str = r#"/** For advanced users. Changes take effect after restarting Sumi. */
{
  "defaultFontFamily": {
    "standard": null, // "standard", "serif", "sansSerif" or "monospace"
    "serif": null,
    "sansSerif": null,
    "monospace": null
  },
  "autoHideMenuBar": false, // Windows/Linux classic window style only
  "searchService": [
    ["Search with Google", "https://google.com/search?q=%s"]
  ],
  // Custom key bindings: "<English menu label>": "<accelerator>"
  "keyBinding": {
    // "Always on Top": "Ctrl+Shift+P"
  },
  "monocolorEmoji": false, // Windows only
  "maxFetchCountOnFileList": 500
}
"#;

impl AdvancedConfig {
    /// Parses `conf.user.json`, falling back field by field to defaults.
    #[must_use]
    pub fn parse(text: &str) -> (Self, Vec<String>) {
        let mut diags = Vec::new();
        let mut cfg = Self::default();
        let Some(Value::Object(map)) = parse_jsonc(text) else {
            diags.push("conf.unparseable".into());
            return (cfg, diags);
        };
        for (key, v) in &map {
            match key.as_str() {
                "defaultFontFamily" => match v {
                    Value::String(s) => match s.as_str() {
                        "standard" => cfg.default_font_family = FontFamily::Standard,
                        "serif" => cfg.default_font_family = FontFamily::Serif,
                        "sansSerif" => cfg.default_font_family = FontFamily::SansSerif,
                        "monospace" => cfg.default_font_family = FontFamily::Monospace,
                        _ => diags.push(key.clone()),
                    },
                    Value::Object(_) | Value::Null => {}
                    _ => diags.push(key.clone()),
                },
                "autoHideMenuBar" => match v.as_bool() {
                    Some(b) => cfg.auto_hide_menu_bar = b,
                    None => diags.push(key.clone()),
                },
                "monocolorEmoji" => match v.as_bool() {
                    Some(b) => cfg.monocolor_emoji = b,
                    None => diags.push(key.clone()),
                },
                "maxFetchCountOnFileList" => match v.as_u64() {
                    Some(n) if n > 0 => cfg.max_fetch_count_on_file_list = n.min(100_000) as u32,
                    _ => diags.push(key.clone()),
                },
                "searchService" => match v.as_array() {
                    Some(items) => {
                        let parsed: Vec<SearchService> = items
                            .iter()
                            .filter_map(|it| match it {
                                Value::Array(pair) if pair.len() == 2 => Some(SearchService {
                                    name: pair[0].as_str()?.to_owned(),
                                    url: pair[1].as_str()?.to_owned(),
                                }),
                                Value::Object(o) => Some(SearchService {
                                    name: o.get("name")?.as_str()?.to_owned(),
                                    url: o.get("url")?.as_str()?.to_owned(),
                                }),
                                _ => None,
                            })
                            .filter(|s| {
                                s.url.starts_with("https://") || s.url.starts_with("http://")
                            })
                            .collect();
                        cfg.search_service = parsed;
                    }
                    None => diags.push(key.clone()),
                },
                "keyBinding" => match v.as_object() {
                    Some(o) => {
                        for (label, accel) in o {
                            match accel.as_str() {
                                Some(a) => {
                                    cfg.key_binding.insert(label.clone(), a.to_owned());
                                }
                                None => diags.push(format!("keyBinding.{label}")),
                            }
                        }
                    }
                    None => diags.push(key.clone()),
                },
                // `flags` (Chromium switches) is not supported (A2).
                _ => diags.push(key.clone()),
            }
        }
        (cfg, diags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::*;

    #[test]
    fn defaults_match_the_spec() {
        let p = Preferences::default();
        assert!(p.markdown.strict);
        assert!(!p.markdown.inline_math);
        assert!(p.markdown.latex_delimiters);
        assert!(!p.markdown.diagrams);
        assert!(!p.markdown.callouts);
        assert!(p.editor.auto_pair_brackets);
        assert!(!p.editor.auto_pair_markdown);
        assert!(!p.file.auto_save);
        assert_eq!(p.file.default_extension, ".md");
        assert_eq!(p.appearance.reading_speed, 382);
        assert_eq!(p.appearance.theme, crate::DEFAULT_THEME);
        assert!(p.general.auto_check_updates);
        assert!(!p.general.include_prerelease);
        assert_eq!(p.markdown.code_indent, 4);
        assert!(p.editor.copy_markdown_as_plain);
        if cfg!(windows) {
            assert_eq!(p.editor.default_line_ending, LineEndingPref::Crlf);
        }
    }

    #[test]
    fn invalid_values_fall_back_individually() {
        let text = r#"{
            // comments are allowed
            "markdown": { "inlineMath": true, "headingStyle": "nonsense", "codeIndent": 9 },
            "appearance": { "fontSize": 30, "zoom": 1.5 },
            "unknown": 1
        }"#;
        let (p, d) = load_preferences(text);
        assert!(p.markdown.inline_math);
        assert_eq!(p.markdown.heading_style, HeadingStylePref::Atx);
        assert_eq!(p.markdown.code_indent, 4);
        assert_eq!(p.appearance.font_size, Some(24));
        assert!((p.appearance.zoom - 1.5).abs() < f32::EPSILON);
        assert!(d.contains(&"markdown.headingStyle".to_owned()));
        assert!(d.contains(&"unknown".to_owned()));
        let (p, d) = load_preferences("{ not json");
        assert_eq!(p.markdown, MarkdownPrefs::default());
        assert_eq!(d[0], "preferences.unparseable");
    }

    #[test]
    fn preferences_round_trip() {
        let p = Preferences {
            version: SCHEMA_VERSION,
            export: serde_json::json!({}),
            ..Preferences::default()
        };
        let (back, d) = load_preferences(&save_preferences(&p));
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(back, p);
    }

    #[test]
    fn advanced_config() {
        let (c, d) = AdvancedConfig::parse(CONF_DEFAULT_JSON);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(c, AdvancedConfig::default());
        let (c, d) = AdvancedConfig::parse(
            r#"{"autoHideMenuBar": true, "keyBinding": {"Always on Top": "Ctrl+Shift+P"}, "flags": []}"#,
        );
        assert!(c.auto_hide_menu_bar);
        assert_eq!(c.key_binding["Always on Top"], "Ctrl+Shift+P");
        assert_eq!(d, vec!["flags".to_owned()]);
    }
}
