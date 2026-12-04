//! Path identity for recent records
//! (`docs/design/workspace.md#sorting-recent-records`).
//!
//! Identity is the absolute, lexically normalized path: `.` and `..` are
//! resolved without touching the disk, trailing separators are dropped and
//! symbolic links are not resolved. The default file systems of Windows (NTFS)
//! and macOS (APFS) are case-insensitive, so paths are compared
//! case-insensitively there; Linux compares them case-sensitively.

use std::path::{Component, Path, PathBuf};

/// How two normalized paths are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathCase {
    /// Byte-exact comparison (Linux).
    Sensitive,
    /// Comparison after Unicode lowercasing (Windows, macOS).
    Insensitive,
}

impl PathCase {
    /// The rule for the platform Sumi is running on.
    #[must_use]
    pub const fn native() -> Self {
        if cfg!(any(windows, target_os = "macos")) {
            Self::Insensitive
        } else {
            Self::Sensitive
        }
    }
}

impl Default for PathCase {
    fn default() -> Self {
        Self::native()
    }
}

/// Lexically normalizes an absolute path; returns `None` for relative paths.
///
/// `..` at the root is ignored, matching how the operating system resolves it.
#[must_use]
pub fn normalize_path(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(parts.last(), Some(Component::Normal(_))) {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    Some(parts.iter().collect())
}

/// Identity key of an already normalized path under `case`.
#[must_use]
pub fn path_key(normalized: &Path, case: PathCase) -> String {
    let text = normalized.to_string_lossy();
    match case {
        PathCase::Sensitive => text.into_owned(),
        PathCase::Insensitive => text.to_lowercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn abs(p: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{p}"))
        } else {
            PathBuf::from(p)
        }
    }

    #[test]
    fn relative_paths_have_no_identity() {
        assert_eq!(normalize_path(Path::new("notes/a.md")), None);
        assert_eq!(normalize_path(Path::new("")), None);
    }

    #[test]
    fn dots_and_trailing_separators_are_normalized_lexically() {
        let raw = abs("/docs/./notes/../notes/a.md");
        assert_eq!(normalize_path(&raw), Some(abs("/docs/notes/a.md")));
        assert_eq!(
            normalize_path(&abs("/docs/notes/")),
            Some(abs("/docs/notes"))
        );
        assert_eq!(normalize_path(&abs("/../docs")), Some(abs("/docs")));
        assert_eq!(normalize_path(&abs("/")), Some(abs("/")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_separators_are_unified() {
        assert_eq!(
            normalize_path(Path::new("C:/Docs/a.md")),
            Some(PathBuf::from(r"C:\Docs\a.md"))
        );
    }

    #[test]
    fn case_rule_decides_the_key() {
        let p = abs("/Docs/A.md");
        assert_eq!(path_key(&p, PathCase::Sensitive), p.to_string_lossy());
        assert_eq!(
            path_key(&p, PathCase::Insensitive),
            path_key(&abs("/docs/a.MD"), PathCase::Insensitive)
        );
        assert_ne!(
            path_key(&p, PathCase::Sensitive),
            path_key(&abs("/docs/a.md"), PathCase::Sensitive)
        );
    }

    #[test]
    fn native_rule_follows_the_platform() {
        let expected = if cfg!(any(windows, target_os = "macos")) {
            PathCase::Insensitive
        } else {
            PathCase::Sensitive
        };
        assert_eq!(PathCase::native(), expected);
        assert_eq!(PathCase::default(), expected);
    }
}
