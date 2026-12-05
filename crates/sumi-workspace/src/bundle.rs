//! Portable document containers
//! (`docs/design/workspace.md#portable-document-containers`,
//! `docs/design/document.md#directory-archive-containers`).
//!
//! A `.textbundle` is a folder holding `info.json`, the body `text.md` (or
//! `text.` plus another Markdown extension) and an `assets/` folder. A
//! `.textpack` is the same content in a ZIP archive: it is extracted into a
//! temporary folder when opened, edited as a `.textbundle`, and recompressed
//! over the original file when saved. Extraction rejects members with
//! absolute paths or `..` traversal.

use crate::file_types::MARKDOWN_EXTENSIONS;
use crate::path_identity::{PathCase, normalize_path, path_key};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};

/// Metadata member of a container.
pub const INFO_JSON: &str = "info.json";

/// Attachment folder of a container.
pub const ASSETS_DIR: &str = "assets";

/// Body member stem (`text.md`).
pub const BODY_STEM: &str = "text";

/// Errors reading or writing containers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BundleError {
    /// No `text.<Markdown extension>` member.
    #[error("{0} has no text member")]
    NoBody(PathBuf),
    /// The target already exists.
    #[error("{0} already exists")]
    AlreadyExists(PathBuf),
    /// An archive member has an absolute path or escapes with `..`.
    #[error("archive member {0:?} has an unsafe path")]
    UnsafeMember(String),
    /// The archive is not a valid ZIP file.
    #[error("invalid archive {path}: {message}")]
    InvalidArchive {
        /// Archive path.
        path: PathBuf,
        /// Parser message.
        message: String,
    },
    /// An I/O failure.
    #[error("container I/O on {path} failed: {message}")]
    Io {
        /// Affected path.
        path: PathBuf,
        /// Operating-system message.
        message: String,
    },
}

impl BundleError {
    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoBody(_) => "workspace.bundle.noBody",
            Self::AlreadyExists(_) => "workspace.bundle.alreadyExists",
            Self::UnsafeMember(_) => "workspace.bundle.unsafeMember",
            Self::InvalidArchive { .. } => "workspace.bundle.invalidArchive",
            Self::Io { .. } => "workspace.bundle.io",
        }
    }

    /// Localization key of the user-facing message.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            Self::NoBody(_) => "workspace.error.bundle_no_body",
            Self::AlreadyExists(_) => "workspace.error.already_exists",
            Self::UnsafeMember(_) => "workspace.error.bundle_unsafe_member",
            Self::InvalidArchive { .. } => "workspace.error.bundle_invalid_archive",
            Self::Io { .. } => "workspace.error.io",
        }
    }

    fn io(path: &Path, e: &dyn std::fmt::Display) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        }
    }
}

/// Finds the body member of the bundle folder `root`: `text.md` first, then
/// `text.` plus the other Markdown extensions in their listed order.
///
/// # Errors
/// [`BundleError::NoBody`] when there is none.
pub fn find_body(root: &Path) -> Result<PathBuf, BundleError> {
    let mut found: Vec<(usize, PathBuf)> = Vec::new();
    let reader = fs::read_dir(root).map_err(|e| BundleError::io(root, &e))?;
    for entry in reader.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let stem_ok = path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(BODY_STEM));
        let rank = path.extension().and_then(|e| e.to_str()).and_then(|ext| {
            MARKDOWN_EXTENSIONS
                .iter()
                .position(|k| k.eq_ignore_ascii_case(ext))
        });
        if let (true, Some(rank)) = (stem_ok, rank) {
            found.push((rank, path));
        }
    }
    found.sort();
    found
        .into_iter()
        .next()
        .map(|(_, p)| p)
        .ok_or_else(|| BundleError::NoBody(root.to_path_buf()))
}

/// The `info.json` written for a new container.
#[must_use]
pub fn default_info(creator_identifier: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("version".into(), Value::from(2));
    map.insert("type".into(), Value::from("net.daringfireball.markdown"));
    map.insert("transient".into(), Value::from(false));
    map.insert("creatorIdentifier".into(), Value::from(creator_identifier));
    map
}

/// Writes `bytes` to `target` via a same-folder temporary file, `sync_all`
/// and an atomic replace.
fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), BundleError> {
    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| BundleError::io(target, &e))?;
    tmp.write_all(bytes)
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(|e| BundleError::io(target, &e))?;
    tmp.persist(target)
        .map_err(|e| BundleError::io(target, &e.error))?;
    Ok(())
}

/// Creates a new, empty `.textbundle` folder at `root` with `info.json`, an
/// empty `text.<body_ext>` and `assets/`. Returns the body path.
///
/// # Errors
/// Existing target or I/O failure.
pub fn create_text_bundle(
    root: &Path,
    creator_identifier: &str,
    body_ext: &str,
) -> Result<PathBuf, BundleError> {
    fs::create_dir(root).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            BundleError::AlreadyExists(root.to_path_buf())
        } else {
            BundleError::io(root, &e)
        }
    })?;
    let info = Value::Object(default_info(creator_identifier)).to_string();
    write_atomic(&root.join(INFO_JSON), info.as_bytes())?;
    let assets = root.join(ASSETS_DIR);
    fs::create_dir(&assets).map_err(|e| BundleError::io(&assets, &e))?;
    let ext = if body_ext.is_empty() { "md" } else { body_ext };
    let body = root.join(format!("{BODY_STEM}.{ext}"));
    write_atomic(&body, b"")?;
    Ok(body)
}

/// Makes sure the bundle has an `info.json` when it is saved: a missing or
/// unreadable one is replaced by [`default_info`]; an existing object is left
/// untouched, preserving every key. Returns whether a file was written.
///
/// # Errors
/// I/O failure.
pub fn ensure_info(root: &Path, creator_identifier: &str) -> Result<bool, BundleError> {
    let path = root.join(INFO_JSON);
    let existing = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    if matches!(existing, Some(Value::Object(_))) {
        return Ok(false);
    }
    let info = Value::Object(default_info(creator_identifier)).to_string();
    write_atomic(&path, info.as_bytes())?;
    Ok(true)
}

/// Removes attachments under `assets/` that the body no longer references,
/// backing each one up first by moving it to the same relative path under
/// `backup_dir` (an application-managed folder). `referenced` holds the
/// body's relative attachment targets, resolved against the bundle root
/// (e.g. `assets/a.png`, `./assets/b.png`). Returns the removed paths
/// relative to the root, sorted.
///
/// # Errors
/// I/O failure; files already backed up stay in `backup_dir`.
pub fn clean_unreferenced_assets(
    root: &Path,
    referenced: &[PathBuf],
    backup_dir: &Path,
) -> Result<Vec<PathBuf>, BundleError> {
    let case = PathCase::native();
    let key_of = |rel: &Path| -> Option<String> {
        if rel.is_absolute() {
            return None;
        }
        normalize_path(&root.join(rel)).map(|p| path_key(&p, case))
    };
    let keep: HashSet<String> = referenced.iter().filter_map(|r| key_of(r)).collect();
    let assets = root.join(ASSETS_DIR);
    let mut stale = Vec::new();
    let mut stack = vec![assets];
    while let Some(dir) = stack.pop() {
        let Ok(reader) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in reader.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            if key_of(rel).is_some_and(|k| !keep.contains(&k)) {
                stale.push(rel.to_path_buf());
            }
        }
    }
    stale.sort();
    for rel in &stale {
        let from = root.join(rel);
        let to = backup_dir.join(rel);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| BundleError::io(parent, &e))?;
        }
        // Back up first (copy), then delete the original.
        fs::copy(&from, &to).map_err(|e| BundleError::io(&to, &e))?;
        fs::remove_file(&from).map_err(|e| BundleError::io(&from, &e))?;
    }
    Ok(stale)
}

/// A `.textpack` extracted for editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedTextPack {
    /// The archive (the document path).
    pub pack: PathBuf,
    /// The folder the archive was extracted into.
    pub extract_dir: PathBuf,
    /// The bundle folder inside `extract_dir` (attachments resolve here).
    pub bundle_root: PathBuf,
    /// The body member.
    pub body: PathBuf,
    /// Name of the single top-level `*.textbundle` folder of the archive, if
    /// the archive wraps its members in one; kept when repacking.
    pub wrapper: Option<String>,
}

fn invalid(path: &Path, e: &dyn std::fmt::Display) -> BundleError {
    BundleError::InvalidArchive {
        path: path.to_path_buf(),
        message: e.to_string(),
    }
}

/// Extracts the `.textpack` at `pack` into `extract_dir` (an empty or new
/// application-managed temporary folder).
///
/// # Errors
/// Invalid archive, unsafe member path, missing body or I/O failure.
pub fn extract_textpack(pack: &Path, extract_dir: &Path) -> Result<ExtractedTextPack, BundleError> {
    let (mut archive, members) = open_textpack(pack)?;
    fs::create_dir_all(extract_dir).map_err(|e| BundleError::io(extract_dir, &e))?;
    for (i, rel, is_dir) in &members {
        let target = extract_dir.join(rel);
        if *is_dir {
            fs::create_dir_all(&target).map_err(|e| BundleError::io(&target, &e))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| BundleError::io(parent, &e))?;
        }
        let mut member = archive.by_index(*i).map_err(|e| invalid(pack, &e))?;
        let mut out = fs::File::create(&target).map_err(|e| BundleError::io(&target, &e))?;
        io::copy(&mut member, &mut out).map_err(|e| BundleError::io(&target, &e))?;
    }
    let wrapper = single_wrapper(members.iter().map(|(_, rel, _)| rel.as_path()));
    let bundle_root = wrapper
        .as_ref()
        .map_or_else(|| extract_dir.to_path_buf(), |w| extract_dir.join(w));
    let body = find_body(&bundle_root)?;
    Ok(ExtractedTextPack {
        pack: pack.to_path_buf(),
        extract_dir: extract_dir.to_path_buf(),
        bundle_root,
        body,
        wrapper,
    })
}

type Members = Vec<(usize, PathBuf, bool)>;

/// Opens the archive and validates every member path (nothing is written).
fn open_textpack(pack: &Path) -> Result<(zip::ZipArchive<fs::File>, Members), BundleError> {
    let file = fs::File::open(pack).map_err(|e| BundleError::io(pack, &e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| invalid(pack, &e))?;
    let mut members = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let member = archive.by_index(i).map_err(|e| invalid(pack, &e))?;
        let raw = String::from_utf8_lossy(member.name_raw()).into_owned();
        // `enclosed_name` rejects names escaping with `..` but strips a
        // leading root, so absolute names are rejected explicitly.
        let rel = match member.enclosed_name() {
            Some(rel) if !is_absolute_member(&raw) => rel,
            _ => return Err(BundleError::UnsafeMember(raw)),
        };
        members.push((i, rel, member.is_dir()));
    }
    Ok((archive, members))
}

/// The validated members of the `.textpack` at `pack` as `(relative path,
/// is directory)`, in archive order, without extracting anything. Callers
/// that track temporary resources use it to record every path
/// [`extract_textpack`] will create before it runs.
///
/// # Errors
/// Invalid archive, unsafe member path or I/O failure.
pub fn textpack_members(pack: &Path) -> Result<Vec<(PathBuf, bool)>, BundleError> {
    let (_, members) = open_textpack(pack)?;
    Ok(members
        .into_iter()
        .map(|(_, rel, is_dir)| (rel, is_dir))
        .collect())
}

/// Whether an archive member name is absolute on any platform (`/x`, `\x`,
/// `C:x`).
fn is_absolute_member(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with(['/', '\\'])
        || (bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
}

/// The common first component of all members when it is a `*.textbundle`
/// folder (and not every member is that folder itself).
fn single_wrapper<'a>(mut rels: impl Iterator<Item = &'a Path>) -> Option<String> {
    let first = rels.next()?;
    let top = first.components().next()?;
    let Component::Normal(name) = top else {
        return None;
    };
    let name = name.to_str()?.to_owned();
    let is_bundle = Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(crate::file_types::TEXTBUNDLE_EXTENSION));
    if !is_bundle {
        return None;
    }
    let all = std::iter::once(first)
        .chain(rels)
        .all(|r| r.components().next() == Some(Component::Normal(name.as_ref())));
    all.then_some(name)
}

/// Recompresses the edited bundle and writes it back over the original
/// archive (same-folder temporary file, `sync_all`, atomic replace).
///
/// # Errors
/// I/O or archive failure; the original archive is untouched on failure.
pub fn repack_textpack(extracted: &ExtractedTextPack) -> Result<(), BundleError> {
    let pack = &extracted.pack;
    let dir = pack.parent().unwrap_or_else(|| Path::new("."));
    let tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| BundleError::io(pack, &e))?;
    let mut writer = zip::ZipWriter::new(tmp);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let prefix = extracted
        .wrapper
        .as_ref()
        .map(|w| format!("{w}/"))
        .unwrap_or_default();
    if !prefix.is_empty() {
        writer
            .add_directory(prefix.clone(), options)
            .map_err(|e| invalid(pack, &e))?;
    }
    let mut stack = vec![extracted.bundle_root.clone()];
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    while let Some(d) = stack.pop() {
        let reader = fs::read_dir(&d).map_err(|e| BundleError::io(&d, &e))?;
        for entry in reader {
            let entry = entry.map_err(|e| BundleError::io(&d, &e))?;
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(path.clone());
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    dirs.sort();
    files.sort();
    let member_name = |path: &Path| -> String {
        let rel = path.strip_prefix(&extracted.bundle_root).unwrap_or(path);
        let joined: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        format!("{prefix}{}", joined.join("/"))
    };
    for d in &dirs {
        writer
            .add_directory(format!("{}/", member_name(d)), options)
            .map_err(|e| invalid(pack, &e))?;
    }
    for f in &files {
        writer
            .start_file(member_name(f), options)
            .map_err(|e| invalid(pack, &e))?;
        let mut input = fs::File::open(f).map_err(|e| BundleError::io(f, &e))?;
        io::copy(&mut input, &mut writer).map_err(|e| BundleError::io(f, &e))?;
    }
    let tmp = writer.finish().map_err(|e| invalid(pack, &e))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| BundleError::io(pack, &e))?;
    tmp.persist(pack)
        .map_err(|e| BundleError::io(pack, &e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::io::Read as _;

    #[test]
    fn create_and_find_body() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Doc.textbundle");
        let body = create_text_bundle(&root, "app.sumi", "md").unwrap();
        assert_eq!(body, root.join("text.md"));
        assert!(root.join(ASSETS_DIR).is_dir());
        let info: Value =
            serde_json::from_str(&fs::read_to_string(root.join(INFO_JSON)).unwrap()).unwrap();
        assert_eq!(
            info,
            serde_json::json!({"version":2,"type":"net.daringfireball.markdown","transient":false,"creatorIdentifier":"app.sumi"})
        );
        assert_eq!(
            create_text_bundle(&root, "x", "md"),
            Err(BundleError::AlreadyExists(root.clone()))
        );
        fs::remove_file(root.join("text.md")).unwrap();
        fs::write(root.join("text.markdown"), "").unwrap();
        fs::write(root.join("text.png"), "").unwrap();
        assert_eq!(find_body(&root).unwrap(), root.join("text.markdown"));
        fs::remove_file(root.join("text.markdown")).unwrap();
        assert_eq!(find_body(&root), Err(BundleError::NoBody(root.clone())));
    }

    #[test]
    fn info_json_keeps_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let custom = r#"{"version":2,"type":"x","custom":{"k":1}}"#;
        fs::write(root.join(INFO_JSON), custom).unwrap();
        assert!(!ensure_info(root, "app").unwrap());
        assert_eq!(fs::read_to_string(root.join(INFO_JSON)).unwrap(), custom);
        fs::write(root.join(INFO_JSON), "not json").unwrap();
        assert!(ensure_info(root, "app").unwrap());
        let v: Value =
            serde_json::from_str(&fs::read_to_string(root.join(INFO_JSON)).unwrap()).unwrap();
        assert_eq!(v["creatorIdentifier"], "app");
    }

    #[test]
    fn unreferenced_assets_are_backed_up_then_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("D.textbundle");
        create_text_bundle(&root, "app", "md").unwrap();
        fs::create_dir_all(root.join("assets/sub")).unwrap();
        for name in ["assets/used.png", "assets/stale.png", "assets/sub/old.png"] {
            fs::write(root.join(name), name).unwrap();
        }
        let backup = dir.path().join("backup");
        let removed = clean_unreferenced_assets(
            &root,
            &[
                PathBuf::from("./assets/used.png"),
                PathBuf::from("/abs.png"),
            ],
            &backup,
        )
        .unwrap();
        assert_eq!(
            removed,
            [
                PathBuf::from("assets").join("stale.png"),
                PathBuf::from("assets").join("sub").join("old.png")
            ]
        );
        assert!(root.join("assets/used.png").exists());
        assert!(!root.join("assets/stale.png").exists());
        assert_eq!(
            fs::read_to_string(backup.join("assets/sub/old.png")).unwrap(),
            "assets/sub/old.png"
        );
    }

    fn make_zip(path: &Path, members: &[(&str, &[u8])]) {
        let file = fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in members {
            if name.ends_with('/') {
                w.add_directory(*name, opts).unwrap();
            } else {
                w.start_file(*name, opts).unwrap();
                w.write_all(bytes).unwrap();
            }
        }
        w.finish().unwrap();
    }

    fn zip_names(path: &Path) -> Vec<String> {
        let mut a = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        let mut names: Vec<String> = (0..a.len())
            .map(|i| a.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn textpack_round_trip_flat_layout() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Doc.textpack");
        make_zip(
            &pack,
            &[
                ("info.json", b"{\"version\":2}"),
                ("text.md", b"# Hi"),
                ("assets/", b""),
                ("assets/a.png", b"png"),
            ],
        );
        let tmp = dir.path().join("extract");
        assert_eq!(
            textpack_members(&pack).unwrap(),
            [
                (PathBuf::from("info.json"), false),
                (PathBuf::from("text.md"), false),
                (PathBuf::from("assets"), true),
                (PathBuf::from("assets").join("a.png"), false),
            ]
        );
        let ex = extract_textpack(&pack, &tmp).unwrap();
        assert_eq!(ex.wrapper, None);
        assert_eq!(ex.bundle_root, tmp);
        assert_eq!(fs::read_to_string(&ex.body).unwrap(), "# Hi");
        fs::write(&ex.body, "# Edited").unwrap();
        repack_textpack(&ex).unwrap();
        assert_eq!(
            zip_names(&pack),
            ["assets/", "assets/a.png", "info.json", "text.md"]
        );
        let mut a = zip::ZipArchive::new(fs::File::open(&pack).unwrap()).unwrap();
        let mut body = String::new();
        a.by_name("text.md")
            .unwrap()
            .read_to_string(&mut body)
            .unwrap();
        assert_eq!(body, "# Edited");
    }

    #[test]
    fn textpack_wrapped_layout_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Doc.textpack");
        make_zip(
            &pack,
            &[
                ("Doc.textbundle/", b""),
                ("Doc.textbundle/text.md", b"body"),
                ("Doc.textbundle/info.json", b"{}"),
            ],
        );
        let ex = extract_textpack(&pack, &dir.path().join("x")).unwrap();
        assert_eq!(ex.wrapper.as_deref(), Some("Doc.textbundle"));
        assert_eq!(ex.bundle_root, dir.path().join("x").join("Doc.textbundle"));
        repack_textpack(&ex).unwrap();
        assert_eq!(
            zip_names(&pack),
            [
                "Doc.textbundle/",
                "Doc.textbundle/info.json",
                "Doc.textbundle/text.md"
            ]
        );
    }

    #[test]
    fn textpack_rejects_traversal_and_absolute_members() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "../evil.md",
            "/abs/evil.md",
            "a/../../evil.md",
            "C:/evil.md",
            r"\\srv\evil.md",
        ] {
            let pack = dir.path().join("bad.textpack");
            make_zip(&pack, &[("text.md", b"x"), (bad, b"evil")]);
            let out = dir.path().join("out");
            assert_eq!(
                textpack_members(&pack),
                Err(BundleError::UnsafeMember(bad.to_owned()))
            );
            let err = extract_textpack(&pack, &out).unwrap_err();
            assert_eq!(err, BundleError::UnsafeMember(bad.to_owned()), "{bad}");
            // Nothing was written.
            assert!(!out.exists());
            assert!(!dir.path().join("evil.md").exists());
        }
        let not_zip = dir.path().join("plain.textpack");
        fs::write(&not_zip, "nope").unwrap();
        assert!(matches!(
            extract_textpack(&not_zip, &dir.path().join("o2")),
            Err(BundleError::InvalidArchive { .. })
        ));
    }
}
