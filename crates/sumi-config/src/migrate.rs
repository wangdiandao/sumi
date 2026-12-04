//! One-time settings migrations by schema version
//! (`docs/design/document.md#settings-storage-migration`).

use serde_json::Value;

/// Upgrades an older preferences object to the current schema. Each step is
/// applied once, in order, keyed by the stored `version`.
#[must_use]
pub fn migrate(mut value: Value) -> Value {
    let version = value.get("version").and_then(Value::as_u64).unwrap_or(0);
    if version < 1 {
        // v0 → v1: settings written before versioning stored `theme` at the top level.
        if let Some(obj) = value.as_object_mut()
            && let Some(theme) = obj.remove("theme")
        {
            let appearance = obj
                .entry("appearance")
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let Some(a) = appearance.as_object_mut() {
                a.entry("theme").or_insert(theme);
            }
        }
    }
    if let Some(obj) = value.as_object_mut() {
        obj.insert("version".into(), Value::from(crate::store::SCHEMA_VERSION));
    }
    value
}

/// Preferences written on first install: platform line ending, exports keep
/// single newlines, strict mode on, copy Markdown source as plain text on
/// (`docs/design/settings.md#settings-storage`).
#[must_use]
pub fn first_install() -> crate::Preferences {
    let mut p = crate::Preferences {
        version: crate::store::SCHEMA_VERSION,
        ..crate::Preferences::default()
    };
    p.editor.default_line_ending = crate::prefs::LineEndingPref::platform_default();
    p.markdown.export_preserve_single_newline = true;
    p.markdown.strict = true;
    p.editor.copy_markdown_as_plain = true;
    p.export = serde_json::Value::Object(serde_json::Map::new());
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v0_theme_moves_into_appearance() {
        let v = migrate(serde_json::json!({"theme": "zhiye"}));
        assert_eq!(v["appearance"]["theme"], "zhiye");
        assert_eq!(v["version"], 1);
        let (p, _) = crate::load_preferences(r#"{"theme": "zhiye"}"#);
        assert_eq!(p.appearance.theme, "zhiye");
    }
}
