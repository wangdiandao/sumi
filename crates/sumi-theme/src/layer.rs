//! Layering of theme files: tolerant, per-token, never failing the app.
//!
//! Each layer is a (possibly partial) theme object. Its leaves are applied one
//! by one onto the current theme; a leaf that is unknown or whose value is
//! invalid is skipped and reported, and every valid leaf is kept (the same
//! policy as `sumi-config` preferences). Arrays (font lists, breakpoints) are
//! replaced as a whole.

use crate::schema::Theme;
use serde_json::{Map, Value};
use std::fmt;

/// What went wrong with a theme file or token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// The file exists but could not be read.
    Unreadable,
    /// The file is not valid JSON (comments allowed) or not an object.
    Unparseable,
    /// The token is not part of the schema.
    UnknownKey,
    /// The token's value has the wrong type or is out of range.
    InvalidValue,
    /// User override files cannot change a theme's `name` or `mode`.
    NotOverridable,
    /// A user theme file uses the ID of a built-in theme and is ignored.
    ReservedId,
    /// The requested theme is not installed; the default theme is used.
    ThemeNotFound,
}

/// One problem found while loading themes; the offending part is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// File name (e.g. `base.user.json`) or theme ID the problem belongs to.
    pub source: String,
    /// Dotted token path (e.g. `colors.focus.blurText`); empty for the whole file.
    pub key: String,
    /// Problem kind.
    pub kind: DiagnosticKind,
}

impl Diagnostic {
    pub(crate) fn new(source: &str, key: impl Into<String>, kind: DiagnosticKind) -> Self {
        Self {
            source: source.to_owned(),
            key: key.into(),
            kind,
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.key.is_empty() {
            write!(f, "{}: {:?}", self.source, self.kind)
        } else {
            write!(f, "{}: {}: {:?}", self.source, self.key, self.kind)
        }
    }
}

/// Keys allowed at the top level besides the theme sections.
const IGNORED_TOP_LEVEL: &[&str] = &["$schema"];

/// Theme keys that only a theme file (not a user override) may set.
const IDENTITY_KEYS: &[&str] = &["name", "mode"];

/// Open maps inside the schema: any key is a token there.
const OPEN_MAPS: &[&[&str]] = &[&["diagram", "mermaidGantt"]];

fn accepts(candidate: &Value) -> bool {
    serde_json::from_value::<Theme>(candidate.clone()).is_ok_and(|t| t.is_valid())
}

fn get<'a>(root: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(root, |v, k| v.get(k))
}

fn get_mut<'a>(root: &'a mut Value, path: &[String]) -> Option<&'a mut Value> {
    path.iter().try_fold(root, |v, k| v.get_mut(k))
}

struct Layer<'a> {
    source: &'a str,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Layer<'_> {
    fn merge(&mut self, base: &mut Value, path: &mut Vec<String>, value: &Value) {
        if let (Some(Value::Object(_)), Value::Object(fields)) = (get(base, path), value) {
            for (key, v) in fields {
                path.push(key.clone());
                self.merge(base, path, v);
                path.pop();
            }
            return;
        }
        let Some((key, parent_path)) = path.split_last() else {
            return;
        };
        let mut candidate = base.clone();
        if let Some(Value::Object(parent)) = get_mut(&mut candidate, parent_path) {
            parent.insert(key.clone(), value.clone());
        }
        if accepts(&candidate) {
            *base = candidate;
            return;
        }
        let known = get(base, path).is_some()
            || OPEN_MAPS
                .iter()
                .any(|m| m.iter().copied().eq(parent_path.iter().map(String::as_str)));
        let kind = if known {
            DiagnosticKind::InvalidValue
        } else {
            DiagnosticKind::UnknownKey
        };
        self.diagnostics
            .push(Diagnostic::new(self.source, path.join("."), kind));
    }
}

/// Applies the layer `layer` (a parsed JSON object) onto `base`, the serialized
/// form of a valid theme. With `allow_identity` false (user overrides),
/// `name` and `mode` are rejected.
pub(crate) fn apply_layer(
    base: &mut Value,
    layer: &Value,
    source: &str,
    allow_identity: bool,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Value::Object(fields) = layer else {
        diagnostics.push(Diagnostic::new(source, "", DiagnosticKind::Unparseable));
        return;
    };
    let mut l = Layer {
        source,
        diagnostics,
    };
    for (key, value) in fields {
        if IGNORED_TOP_LEVEL.contains(&key.as_str()) {
            continue;
        }
        if !allow_identity && IDENTITY_KEYS.contains(&key.as_str()) {
            l.diagnostics.push(Diagnostic::new(
                source,
                key.clone(),
                DiagnosticKind::NotOverridable,
            ));
            continue;
        }
        l.merge(base, &mut vec![key.clone()], value);
    }
}

/// Parses a layer's text (JSON with comments).
pub(crate) fn parse_layer(
    text: &str,
    source: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Value> {
    match sumi_config::parse_jsonc(text) {
        Some(v @ Value::Object(_)) => Some(v),
        _ => {
            diagnostics.push(Diagnostic::new(source, "", DiagnosticKind::Unparseable));
            None
        }
    }
}

/// Serializes a theme into the merge base.
pub(crate) fn to_base(theme: &Theme) -> Value {
    serde_json::to_value(theme).unwrap_or_else(|_| Value::Object(Map::new()))
}

/// Turns a merged base back into a theme; `fallback` if it somehow does not parse.
pub(crate) fn from_base(base: Value, fallback: &Theme) -> Theme {
    serde_json::from_value::<Theme>(base)
        .ok()
        .filter(Theme::is_valid)
        .unwrap_or_else(|| fallback.clone())
}
