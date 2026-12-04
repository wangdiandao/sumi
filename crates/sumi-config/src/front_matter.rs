//! File-level settings from YAML front matter
//! (`docs/design/document.md#file-level-extension-metadata-keys`, `#file-metadata`).
//!
//! Only plain top-level `key: value` scalars are interpreted; everything else
//! stays document text. No YAML tags, anchors-as-code or includes are ever
//! evaluated, and no field can enable a command or widen file access.

/// The application key prefix, defined by code points
/// U+0074 U+0079 U+0070 U+006F U+0072 U+0061.
#[must_use]
pub fn app_key_prefix() -> String {
    ['\u{74}', '\u{79}', '\u{70}', '\u{6F}', '\u{72}', '\u{61}']
        .iter()
        .collect()
}

/// Settings a file may override (`docs/design/settings.md#file-settings-window`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileSettings {
    /// `title`.
    pub title: Option<String>,
    /// `author`.
    pub author: Option<String>,
    /// P-`root-url`: image path resolution root.
    pub image_root: Option<String>,
    /// P-`copy-images-to`: image copy destination template (or `upload`).
    pub copy_images_to: Option<String>,
    /// Default code language for this file.
    pub default_code_language: Option<String>,
    /// Line ending (`crlf` / `lf`).
    pub line_ending: Option<String>,
    /// Export overrides (`P-export-*` and PDF/HTML fields), only honoured when
    /// "read YAML and override export settings" is on.
    pub export: Vec<(String, String)>,
}

/// Keys written by the File Settings window, in window order.
pub const FILE_SETTING_KEYS: &[&str] = &[
    "title",
    "author",
    "-default-code-language",
    "-line-ending",
    "-root-url",
    "-copy-images-to",
    "-export-paper",
    "-export-margin",
    "-export-margin-top",
    "-export-margin-bottom",
    "-export-margin-left",
    "-export-margin-right",
    "-export-header",
    "-export-footer",
    "-export-append-head",
    "-export-append-body",
];

fn full_key(k: &str) -> String {
    if k.starts_with('-') {
        format!("{}{k}", app_key_prefix())
    } else {
        k.to_owned()
    }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        let inner = &v[1..v.len() - 1];
        if v.starts_with('"') {
            return inner.replace("\\\"", "\"").replace("\\\\", "\\");
        }
        return inner.replace("''", "'");
    }
    // Strip trailing comments.
    match v.find(" #") {
        Some(i) => v[..i].trim_end().to_owned(),
        None => v.to_owned(),
    }
}

/// Top-level scalar `key: value` pairs of a YAML body. Nested blocks, lists
/// and tagged values are skipped.
#[must_use]
pub fn scalar_fields(yaml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in yaml.lines() {
        if line.starts_with([' ', '\t', '-', '#']) || line.trim().is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if k.is_empty() || v.is_empty() || v.starts_with(['!', '&', '*', '|', '>', '[', '{']) {
            continue;
        }
        out.push((k.to_owned(), unquote(v)));
    }
    out
}

impl FileSettings {
    /// Reads the recognized keys from front matter text (body only).
    #[must_use]
    pub fn from_front_matter(yaml: &str) -> Self {
        let prefix = app_key_prefix();
        let mut s = Self::default();
        for (k, v) in scalar_fields(yaml) {
            match k.as_str() {
                "title" => s.title = Some(v),
                "author" => s.author = Some(v),
                _ => {
                    let Some(rest) = k.strip_prefix(&prefix) else {
                        continue;
                    };
                    match rest {
                        "-root-url" => s.image_root = Some(v),
                        "-copy-images-to" => s.copy_images_to = Some(v),
                        "-default-code-language" => s.default_code_language = Some(v),
                        "-line-ending" => {
                            let lower = v.to_ascii_lowercase();
                            if lower == "crlf" || lower == "lf" {
                                s.line_ending = Some(lower);
                            }
                        }
                        r if r.starts_with("-export-") => s.export.push((r[8..].to_owned(), v)),
                        _ => {}
                    }
                }
            }
        }
        s
    }
}

fn quote(v: &str) -> String {
    let needs = v.is_empty()
        || v.contains([
            ':', '#', '"', '\'', '{', '}', '[', ']', ',', '&', '*', '!', '|', '>', '%', '@', '`',
        ])
        || v.starts_with([' ', '-', '?'])
        || v.ends_with(' ');
    if needs {
        format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        v.to_owned()
    }
}

/// Sets (or removes with `None`) a file-setting key in front matter body text,
/// keeping every other line unchanged. `key` is a [`FILE_SETTING_KEYS`] entry.
#[must_use]
pub fn set_field(yaml: &str, key: &str, value: Option<&str>) -> String {
    let full = full_key(key);
    let mut lines: Vec<String> = yaml.lines().map(str::to_owned).collect();
    let pos = lines.iter().position(|l| {
        !l.starts_with([' ', '\t']) && l.split_once(':').is_some_and(|(k, _)| k.trim() == full)
    });
    match (pos, value) {
        (Some(i), Some(v)) => lines[i] = format!("{full}: {}", quote(v)),
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(v)) => lines.push(format!("{full}: {}", quote(v))),
        (None, None) => {}
    }
    lines.join("\n")
}

/// Expands path template variables (`${filename}` = document name without extension).
#[must_use]
pub fn expand_path_template(template: &str, file_stem: Option<&str>) -> String {
    template.replace("${filename}", file_stem.unwrap_or("Untitled"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_exact_keys() {
        let p = app_key_prefix();
        assert_eq!(p, "typora");
        let yaml = format!(
            "title: \"Hello: World\"\nauthor: Me\n{p}-root-url: ./media\n{p}-root-urlx: nope\n{p}-copy-images-to: ./img\n\
             nested:\n  a: 1\nevil: !!python/object x\n{p}-export-paper: A4\n"
        );
        let s = FileSettings::from_front_matter(&yaml);
        assert_eq!(s.title.as_deref(), Some("Hello: World"));
        assert_eq!(s.author.as_deref(), Some("Me"));
        assert_eq!(s.image_root.as_deref(), Some("./media"));
        assert_eq!(s.copy_images_to.as_deref(), Some("./img"));
        assert_eq!(s.export, vec![("paper".to_owned(), "A4".to_owned())]);
    }

    #[test]
    fn writes_preserve_other_lines() {
        let yaml = "title: A\ncustom: keep\n";
        let y = set_field(yaml, "-line-ending", Some("lf"));
        assert_eq!(y, "title: A\ncustom: keep\ntypora-line-ending: lf");
        let y = set_field(&y, "title", Some("B: c"));
        assert_eq!(y, "title: \"B: c\"\ncustom: keep\ntypora-line-ending: lf");
        let y = set_field(&y, "-line-ending", None);
        assert_eq!(y, "title: \"B: c\"\ncustom: keep");
        assert_eq!(
            expand_path_template("./${filename}.assets", Some("note")),
            "./note.assets"
        );
    }
}
