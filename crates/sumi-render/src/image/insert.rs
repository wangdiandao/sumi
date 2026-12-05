//! Image insertion planning (`docs/design/rendering.md#inserting-images`).
//!
//! [`plan_insert`] is pure: it computes which file operation is needed (copy,
//! download, save, upload) and the reference text to write, and never touches
//! the disk. Callers run the steps and commit the reference only after every
//! step succeeded; on failure the original reference stays
//! (`#image-task-transactions`, B06).

use std::path::{Component, Path, PathBuf};

use sumi_config::FileSettings;
use sumi_config::prefs::{ImageInsertAction, ImagePrefs};

use crate::url;

/// Where an inserted image comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    /// A local image file (inserted, dropped or typed).
    LocalFile(PathBuf),
    /// An online image (`http`/`https` URL).
    Remote(String),
    /// A pasted bitmap without an original file; saved as PNG.
    PastedBitmap,
}

/// The effective "When Insert Images…" target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertTarget {
    /// No special operation.
    Keep,
    /// Copy into a directory template (`./`, `./assets`,
    /// `./${filename}.assets`, custom, or the file's copy target key).
    Copy(String),
    /// Upload with the configured upload service.
    Upload,
}

/// The effective insertion rule: the file key overrides the global setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertRule {
    /// Target.
    pub target: InsertTarget,
    /// "Apply above rules to local images".
    pub apply_to_local: bool,
    /// "Apply above rules to online images".
    pub apply_to_network: bool,
    /// "Use relative path if possible".
    pub prefer_relative: bool,
    /// "Add `./` for relative path".
    pub add_dot_slash: bool,
    /// "Auto escape image URL when insert".
    pub escape_url: bool,
}

impl InsertRule {
    /// Builds the rule from the global preferences and the file's
    /// front-matter keys. A file's `upload` value only takes effect when
    /// "Allow auto upload images according to YAML settings" is on: file
    /// fields cannot enable uploading by themselves
    /// (`docs/design/settings.md#file-settings-window`).
    #[must_use]
    pub fn from_settings(prefs: &ImagePrefs, file: &FileSettings) -> Self {
        let global = match prefs.insert_action {
            ImageInsertAction::None => InsertTarget::Keep,
            ImageInsertAction::CopyToCurrentFolder => InsertTarget::Copy("./".into()),
            ImageInsertAction::CopyToAssets => InsertTarget::Copy("./assets".into()),
            ImageInsertAction::CopyToFilenameAssets => {
                InsertTarget::Copy("./${filename}.assets".into())
            }
            ImageInsertAction::CopyToCustomFolder => {
                InsertTarget::Copy(prefs.custom_folder.clone())
            }
            ImageInsertAction::Upload => InsertTarget::Upload,
        };
        let target = match file.copy_images_to.as_deref().map(str::trim) {
            Some(v) if is_upload_keyword(v) => {
                if prefs.allow_yaml_upload {
                    InsertTarget::Upload
                } else {
                    global
                }
            }
            Some(v) if !v.is_empty() => InsertTarget::Copy(v.to_owned()),
            _ => global,
        };
        Self {
            target,
            apply_to_local: prefs.apply_to_local,
            apply_to_network: prefs.apply_to_network,
            prefer_relative: prefs.prefer_relative,
            add_dot_slash: prefs.prefer_relative && prefs.add_dot_slash,
            escape_url: prefs.escape_url,
        }
    }
}

fn is_upload_keyword(v: &str) -> bool {
    v == "upload" || (cfg!(target_os = "macos") && v == "ipic")
}

/// A local wall-clock time, used to name pasted bitmaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timestamp {
    /// Year.
    pub year: u16,
    /// Month 1–12.
    pub month: u8,
    /// Day 1–31.
    pub day: u8,
    /// Hour 0–23.
    pub hour: u8,
    /// Minute.
    pub minute: u8,
    /// Second.
    pub second: u8,
    /// Millisecond.
    pub millis: u16,
}

/// `image-<yyyyMMddHHmmssSSS>.png`.
#[must_use]
pub fn pasted_image_name(t: Timestamp) -> String {
    format!(
        "image-{:04}{:02}{:02}{:02}{:02}{:02}{:03}.png",
        t.year, t.month, t.day, t.hour, t.minute, t.second, t.millis
    )
}

/// Inputs that come from the environment.
#[derive(Debug, Clone, Copy)]
pub struct InsertContext<'a> {
    /// The document; `None` for an untitled document.
    pub document_path: Option<&'a Path>,
    /// The application image cache folder (`AppDirs::image_cache`).
    pub image_cache_dir: &'a Path,
    /// Now, for pasted bitmap names.
    pub now: Timestamp,
}

/// One file operation of a plan, in execution order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertStep {
    /// Copy a local file.
    Copy {
        /// Source.
        from: PathBuf,
        /// Destination (must not be overwritten; the plan already picked a
        /// free name).
        to: PathBuf,
    },
    /// Download an online image.
    Download {
        /// URL.
        url: String,
        /// Destination.
        to: PathBuf,
    },
    /// Write the pasted bitmap as PNG.
    SaveBitmap {
        /// Destination.
        to: PathBuf,
    },
    /// Upload a local file; on success the returned URL replaces
    /// [`InsertPlan::reference`].
    Upload {
        /// File to upload.
        file: PathBuf,
    },
}

/// The result of planning one insertion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertPlan {
    /// File operations to run first.
    pub steps: Vec<InsertStep>,
    /// The reference text to write once the steps succeeded.
    pub reference: String,
    /// The rule depends on the document directory but the document is
    /// untitled: the image was placed in the temporary cache and must be
    /// re-planned (as a [`ImageSource::LocalFile`]) after the first save (B07).
    pub deferred: bool,
}

/// Plans inserting `source` under `rule`. `exists` reports whether a path is
/// already taken, so the plan never overwrites an unrelated file.
#[must_use]
pub fn plan_insert(
    source: &ImageSource,
    rule: &InsertRule,
    cx: &InsertContext<'_>,
    exists: &dyn Fn(&Path) -> bool,
) -> InsertPlan {
    let doc_dir = cx.document_path.and_then(Path::parent);
    let applies = match source {
        ImageSource::LocalFile(_) => rule.apply_to_local,
        ImageSource::Remote(_) => rule.apply_to_network,
        ImageSource::PastedBitmap => true,
    };
    let target = if applies {
        &rule.target
    } else {
        &InsertTarget::Keep
    };
    let file_name = match source {
        ImageSource::LocalFile(p) => p.file_name().map_or_else(
            || pasted_image_name(cx.now),
            |n| n.to_string_lossy().into_owned(),
        ),
        ImageSource::Remote(u) => url_file_name(u).unwrap_or_else(|| pasted_image_name(cx.now)),
        ImageSource::PastedBitmap => pasted_image_name(cx.now),
    };

    // Where the file has to end up, and whether a relative template chose it.
    let (dir, relative_rule, deferred) = match target {
        InsertTarget::Keep => match source {
            ImageSource::LocalFile(p) => {
                return InsertPlan {
                    steps: Vec::new(),
                    reference: reference_text(p, doc_dir, rule, false),
                    deferred: false,
                };
            }
            ImageSource::Remote(u) => {
                return InsertPlan {
                    steps: Vec::new(),
                    reference: u.clone(),
                    deferred: false,
                };
            }
            ImageSource::PastedBitmap => (cx.image_cache_dir.to_path_buf(), false, false),
        },
        InsertTarget::Upload => (cx.image_cache_dir.to_path_buf(), false, false),
        InsertTarget::Copy(template) => match expand_template(template, cx.document_path) {
            Some((dir, relative)) => (dir, relative, false),
            None => (cx.image_cache_dir.to_path_buf(), false, true),
        },
    };

    let mut steps = Vec::new();
    let dest = match source {
        ImageSource::LocalFile(from)
            if matches!(target, InsertTarget::Upload)
                || same_path(from.parent().unwrap_or(from), &dir) =>
        {
            // Already in place (or uploaded straight from where it is).
            from.clone()
        }
        ImageSource::LocalFile(from) => {
            let to = free_path(&dir, &file_name, exists);
            steps.push(InsertStep::Copy {
                from: from.clone(),
                to: to.clone(),
            });
            to
        }
        ImageSource::Remote(u) => {
            let to = free_path(&dir, &file_name, exists);
            steps.push(InsertStep::Download {
                url: u.clone(),
                to: to.clone(),
            });
            to
        }
        ImageSource::PastedBitmap => {
            let to = free_path(&dir, &file_name, exists);
            steps.push(InsertStep::SaveBitmap { to: to.clone() });
            to
        }
    };
    if matches!(target, InsertTarget::Upload) {
        steps.push(InsertStep::Upload { file: dest.clone() });
    }
    InsertPlan {
        steps,
        reference: reference_text(&dest, doc_dir, rule, relative_rule),
        deferred,
    }
}

/// Expands a directory template. Returns the directory and whether it is
/// relative to the document; `None` when the template depends on the
/// document but the document is untitled.
fn expand_template(template: &str, document: Option<&Path>) -> Option<(PathBuf, bool)> {
    let template = template.trim();
    let uses_name = template.contains("${filename}");
    let stem = document
        .and_then(Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned());
    let expanded = if uses_name {
        template.replace("${filename}", &stem?)
    } else {
        template.to_owned()
    };
    if Path::new(&expanded).is_absolute() || url::is_windows_absolute(&expanded) {
        return Some((PathBuf::from(expanded), false));
    }
    let doc_dir = document?.parent()?;
    let rel: PathBuf = Path::new(&expanded)
        .components()
        .filter(|c| {
            !matches!(
                c,
                Component::CurDir | Component::RootDir | Component::Prefix(_)
            )
        })
        .collect();
    Some((normalize(&doc_dir.join(rel)), true))
}

/// The last path segment of a URL as a safe file name.
fn url_file_name(u: &str) -> Option<String> {
    let path = u.split(['?', '#']).next()?;
    let after_scheme = path.split_once("://").map_or(path, |(_, r)| r);
    let (_, segment) = after_scheme.rsplit_once('/')?;
    let name: String = url::percent_decode_once(segment)
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    (!name.is_empty()).then(|| name.to_owned())
}

/// `dir/name`, or `dir/stem-1.ext`, `dir/stem-2.ext`, … when taken.
fn free_path(dir: &Path, name: &str, exists: &dyn Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, Some(e)),
        _ => (name, None),
    };
    (1u32..)
        .map(|i| match ext {
            Some(e) => dir.join(format!("{stem}-{i}.{e}")),
            None => dir.join(format!("{stem}-{i}")),
        })
        .find(|p| !exists(p))
        .unwrap_or(first)
}

/// The reference text for `path`: relative when a relative rule placed it
/// or "Use relative path if possible" is on and a relative path exists.
fn reference_text(
    path: &Path,
    doc_dir: Option<&Path>,
    rule: &InsertRule,
    relative_rule: bool,
) -> String {
    let relative = (relative_rule || rule.prefer_relative)
        .then(|| doc_dir.and_then(|d| relative_path(d, path)))
        .flatten();
    let text = match relative {
        Some(rel) => {
            if rule.add_dot_slash && !rel.starts_with("../") {
                format!("./{rel}")
            } else {
                rel
            }
        }
        None => path.to_string_lossy().replace('\\', "/"),
    };
    if rule.escape_url {
        url::percent_encode_path(&text)
    } else {
        text
    }
}

/// Lexical normalization: drops `.` and folds `..` where possible.
fn normalize(path: &Path) -> PathBuf {
    let mut out: Vec<Component<'_>> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            other => out.push(other),
        }
    }
    out.iter().collect()
}

fn component_eq(a: &Component<'_>, b: &Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str()
            .to_string_lossy()
            .to_lowercase()
            .eq(&b.as_os_str().to_string_lossy().to_lowercase())
    } else {
        a == b
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    let (a, b): (Vec<_>, Vec<_>) = (a.components().collect(), b.components().collect());
    a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| component_eq(x, y))
}

/// A `/`-separated relative path from directory `from` to `to`, or `None`
/// when they do not share a root (different drives).
#[must_use]
pub fn relative_path(from: &Path, to: &Path) -> Option<String> {
    let (from, to) = (normalize(from), normalize(to));
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let rooted = |c: &[Component<'_>]| {
        c.first()
            .is_some_and(|f| matches!(f, Component::RootDir | Component::Prefix(_)))
    };
    if !rooted(&from) || !rooted(&to) || !component_eq(&from[0], &to[0]) {
        return None;
    }
    let common = from
        .iter()
        .zip(&to)
        .take_while(|(a, b)| component_eq(a, b))
        .count();
    let mut parts: Vec<String> = vec!["..".into(); from.len() - common];
    parts.extend(
        to[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    const NOW: Timestamp = Timestamp {
        year: 2026,
        month: 12,
        day: 4,
        hour: 9,
        minute: 5,
        second: 7,
        millis: 42,
    };

    fn cx(doc: Option<&str>) -> InsertContext<'_> {
        InsertContext {
            document_path: doc.map(Path::new),
            image_cache_dir: Path::new("/data/images"),
            now: NOW,
        }
    }

    fn rule(prefs: &ImagePrefs, file_key: Option<&str>) -> InsertRule {
        let file = FileSettings {
            copy_images_to: file_key.map(str::to_owned),
            ..FileSettings::default()
        };
        InsertRule::from_settings(prefs, &file)
    }

    fn nothing_exists(_: &Path) -> bool {
        false
    }

    #[test]
    fn pasted_name_format() {
        assert_eq!(pasted_image_name(NOW), "image-20261204090507042.png");
    }

    #[test]
    fn v33_file_key_overrides_global_and_writes_relative_path() {
        let prefs = ImagePrefs::default();
        let r = rule(&prefs, Some("./img"));
        assert_eq!(r.target, InsertTarget::Copy("./img".into()));
        let plan = plan_insert(
            &ImageSource::LocalFile("/tmp/a.png".into()),
            &r,
            &cx(Some("/work/note.md")),
            &nothing_exists,
        );
        assert_eq!(
            plan,
            InsertPlan {
                steps: vec![InsertStep::Copy {
                    from: "/tmp/a.png".into(),
                    to: PathBuf::from("/work/img/a.png"),
                }],
                reference: "img/a.png".into(),
                deferred: false,
            }
        );
    }

    #[test]
    fn default_rule_keeps_paths_and_caches_bitmaps() {
        let r = rule(&ImagePrefs::default(), None);
        let local = plan_insert(
            &ImageSource::LocalFile("/pics/a b.png".into()),
            &r,
            &cx(Some("/work/note.md")),
            &nothing_exists,
        );
        assert_eq!(local.steps, []);
        assert_eq!(local.reference, "/pics/a b.png");
        let pasted = plan_insert(
            &ImageSource::PastedBitmap,
            &r,
            &cx(Some("/work/n.md")),
            &nothing_exists,
        );
        assert_eq!(
            pasted.steps,
            [InsertStep::SaveBitmap {
                to: PathBuf::from("/data/images/image-20261204090507042.png")
            }]
        );
        let remote = plan_insert(
            &ImageSource::Remote("https://x.org/a.png".into()),
            &r,
            &cx(None),
            &nothing_exists,
        );
        assert_eq!(remote.reference, "https://x.org/a.png");
    }

    #[test]
    fn filename_assets_and_collisions() {
        let prefs = ImagePrefs {
            insert_action: ImageInsertAction::CopyToFilenameAssets,
            apply_to_network: true,
            prefer_relative: true,
            add_dot_slash: true,
            escape_url: true,
            ..ImagePrefs::default()
        };
        let r = rule(&prefs, None);
        let taken = |p: &Path| p == Path::new("/work/note.assets/a b.png");
        let plan = plan_insert(
            &ImageSource::LocalFile("/tmp/a b.png".into()),
            &r,
            &cx(Some("/work/note.md")),
            &taken,
        );
        assert_eq!(
            plan.steps,
            [InsertStep::Copy {
                from: "/tmp/a b.png".into(),
                to: PathBuf::from("/work/note.assets/a b-1.png"),
            }]
        );
        assert_eq!(plan.reference, "./note.assets/a%20b-1.png");
        let remote = plan_insert(
            &ImageSource::Remote("https://x.org/p/%E5%9B%BE.png?s=1".into()),
            &r,
            &cx(Some("/work/note.md")),
            &nothing_exists,
        );
        assert_eq!(
            remote.steps,
            [InsertStep::Download {
                url: "https://x.org/p/%E5%9B%BE.png?s=1".into(),
                to: PathBuf::from("/work/note.assets/图.png"),
            }]
        );
    }

    #[test]
    fn rules_respect_apply_switches() {
        let prefs = ImagePrefs {
            insert_action: ImageInsertAction::CopyToAssets,
            apply_to_local: false,
            ..ImagePrefs::default()
        };
        let r = rule(&prefs, None);
        let plan = plan_insert(
            &ImageSource::LocalFile("/tmp/a.png".into()),
            &r,
            &cx(Some("/work/note.md")),
            &nothing_exists,
        );
        assert_eq!(plan.steps, []);
        assert_eq!(plan.reference, "/tmp/a.png");
        // Online images are not downloaded by default.
        let remote = plan_insert(
            &ImageSource::Remote("https://x.org/a.png".into()),
            &r,
            &cx(Some("/work/note.md")),
            &nothing_exists,
        );
        assert_eq!(remote.steps, []);
    }

    #[test]
    fn b07_untitled_documents_defer() {
        let prefs = ImagePrefs {
            insert_action: ImageInsertAction::CopyToAssets,
            ..ImagePrefs::default()
        };
        let r = rule(&prefs, None);
        let plan = plan_insert(
            &ImageSource::LocalFile("/tmp/a.png".into()),
            &r,
            &cx(None),
            &nothing_exists,
        );
        assert!(plan.deferred);
        assert_eq!(
            plan.steps,
            [InsertStep::Copy {
                from: "/tmp/a.png".into(),
                to: PathBuf::from("/data/images/a.png"),
            }]
        );
        // After the first save the cached copy is processed by the rule.
        let after = plan_insert(
            &ImageSource::LocalFile("/data/images/a.png".into()),
            &r,
            &cx(Some("/work/new.md")),
            &nothing_exists,
        );
        assert!(!after.deferred);
        assert_eq!(after.reference, "assets/a.png");
    }

    #[test]
    fn yaml_upload_needs_permission() {
        let prefs = ImagePrefs::default();
        assert_eq!(rule(&prefs, Some("upload")).target, InsertTarget::Keep);
        let allowed = ImagePrefs {
            allow_yaml_upload: true,
            ..ImagePrefs::default()
        };
        let r = rule(&allowed, Some("upload"));
        assert_eq!(r.target, InsertTarget::Upload);
        let plan = plan_insert(
            &ImageSource::PastedBitmap,
            &r,
            &cx(Some("/w/n.md")),
            &nothing_exists,
        );
        let saved = PathBuf::from("/data/images/image-20261204090507042.png");
        assert_eq!(
            plan.steps,
            [
                InsertStep::SaveBitmap { to: saved.clone() },
                InsertStep::Upload { file: saved }
            ]
        );
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path(Path::new("/a/b"), Path::new("/a/c/d.png")).as_deref(),
            Some("../c/d.png")
        );
        assert_eq!(
            relative_path(Path::new("/a/./b/../b"), Path::new("/a/b/x.png")).as_deref(),
            Some("x.png")
        );
        assert_eq!(relative_path(Path::new("a"), Path::new("/a/x.png")), None);
    }
}
