//! `.textbundle` / `.textpack` documents
//! (`docs/design/workspace.md#portable-document-containers`,
//! `docs/design/document.md#directory-archive-containers`; vectors V34, V35).
//!
//! The container formats come from `sumi-workspace` through a test adapter
//! equivalent to the application's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{append, open, opts};
use pretty_assertions::assert_eq;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sumi_document::{DocumentId, EditSettings, Origin};
use sumi_persist::{
    ContainerError, ContainerFormat, ContainerIo, ContainerSupport, DiskStatus, ExternalChange,
    Persistence, Session, StdFs, TempRegistry, UnpackedPack,
};
use sumi_workspace::{BundleError, ContainerKind, ExtractedTextPack};

#[derive(Debug)]
struct Adapter;

fn err(e: &BundleError, path: &Path) -> ContainerError {
    ContainerError {
        path: path.to_path_buf(),
        code: e.code(),
        message: e.to_string(),
    }
}

impl ContainerIo for Adapter {
    fn format_of(&self, path: &Path) -> Option<ContainerFormat> {
        sumi_workspace::container_kind(path).map(|k| match k {
            ContainerKind::TextBundle => ContainerFormat::TextBundle,
            ContainerKind::TextPack => ContainerFormat::TextPack,
        })
    }
    fn find_body(&self, root: &Path) -> Result<PathBuf, ContainerError> {
        sumi_workspace::find_body(root).map_err(|e| err(&e, root))
    }
    fn create_bundle(&self, root: &Path) -> Result<PathBuf, ContainerError> {
        sumi_workspace::create_text_bundle(root, "test", "md").map_err(|e| err(&e, root))
    }
    fn pack_members(&self, pack: &Path) -> Result<Vec<(PathBuf, bool)>, ContainerError> {
        sumi_workspace::textpack_members(pack).map_err(|e| err(&e, pack))
    }
    fn extract_pack(&self, pack: &Path, dir: &Path) -> Result<UnpackedPack, ContainerError> {
        let x = sumi_workspace::extract_textpack(pack, dir).map_err(|e| err(&e, pack))?;
        Ok(UnpackedPack {
            extract_dir: x.extract_dir,
            bundle_root: x.bundle_root,
            body: x.body,
            wrapper: x.wrapper,
        })
    }
    fn ensure_info(&self, root: &Path) -> Result<(), ContainerError> {
        sumi_workspace::ensure_info(root, "test")
            .map(drop)
            .map_err(|e| err(&e, root))
    }
    fn remove_unreferenced(
        &self,
        root: &Path,
        referenced: &[PathBuf],
        backup_dir: &Path,
    ) -> Result<Vec<PathBuf>, ContainerError> {
        sumi_workspace::clean_unreferenced_assets(root, referenced, backup_dir)
            .map_err(|e| err(&e, root))
    }
    fn repack(&self, pack: &Path, u: &UnpackedPack) -> Result<(), ContainerError> {
        sumi_workspace::repack_textpack(&ExtractedTextPack {
            pack: pack.to_path_buf(),
            extract_dir: u.extract_dir.clone(),
            bundle_root: u.bundle_root.clone(),
            body: u.body.clone(),
            wrapper: u.wrapper.clone(),
        })
        .map_err(|e| err(&e, pack))
    }
}

struct Env {
    dir: tempfile::TempDir,
    p: Persistence,
    temp_root: PathBuf,
    backups: PathBuf,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let temp_root = dir.path().join("app-tmp");
    let backups = dir.path().join("backups");
    let (registry, _) = TempRegistry::open(StdFs, &temp_root).unwrap();
    let p = Persistence::new().with_containers(ContainerSupport {
        io: Arc::new(Adapter),
        temp: Arc::new(registry),
        backup_dir: backups.clone(),
    });
    Env {
        dir,
        p,
        temp_root,
        backups,
    }
}

fn set_text(s: &mut Session, text: &str) {
    s.document_mut()
        .replace_all(text, Origin::Typing, 0)
        .unwrap();
}

/// Every file under `root`, relative, `/`-separated, sorted.
fn tree(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap();
                let parts: Vec<_> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                out.push(parts.join("/"));
            }
        }
    }
    out.sort();
    out
}

fn make_bundle(root: &Path) {
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(root.join("info.json"), r#"{"version":2,"custom":1}"#).unwrap();
    fs::write(root.join("text.md"), "# T\n\n![p](assets/p.png)\n").unwrap();
    fs::write(root.join("assets/p.png"), b"PNG").unwrap();
}

#[test]
fn v34_bundle_opens_as_one_document_and_edits_only_the_body() {
    let e = env();
    let root = e.dir.path().join("Doc.textbundle");
    make_bundle(&root);
    let mut s = open(&e.p, 1, &root);
    let canonical = fs::canonicalize(&root).unwrap();
    // The document path is the container; the text is the body member.
    assert_eq!(
        s.document()
            .path()
            .map(|p| p.file_name().unwrap().to_owned()),
        Some("Doc.textbundle".into())
    );
    assert_eq!(s.document().text(), "# T\n\n![p](assets/p.png)\n");
    let c = s.container().unwrap();
    assert_eq!(c.format(), ContainerFormat::TextBundle);
    assert_eq!(
        fs::canonicalize(s.resource_root().unwrap()).unwrap(),
        canonical
    );
    append(&mut s, "more\n");
    e.p.save(&mut s).unwrap();
    assert!(!s.document().is_dirty());
    assert_eq!(
        fs::read_to_string(root.join("text.md")).unwrap(),
        "# T\n\n![p](assets/p.png)\nmore\n"
    );
    // info.json keeps its keys; the referenced image is untouched.
    assert_eq!(
        fs::read_to_string(root.join("info.json")).unwrap(),
        r#"{"version":2,"custom":1}"#
    );
    assert_eq!(fs::read(root.join("assets/p.png")).unwrap(), b"PNG");
    assert_eq!(tree(&root), ["assets/p.png", "info.json", "text.md"]);
    assert!(!e.backups.exists());
}

#[test]
fn v35_unreferenced_bundle_asset_is_backed_up_then_removed() {
    let e = env();
    let root = e.dir.path().join("Doc.textbundle");
    make_bundle(&root);
    fs::remove_file(root.join("info.json")).unwrap();
    let mut s = open(&e.p, 1, &root);
    set_text(&mut s, "# T\n\nno image\n");
    e.p.save(&mut s).unwrap();
    assert_eq!(tree(&root), ["info.json", "text.md"]);
    let info: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("info.json")).unwrap()).unwrap();
    assert_eq!(info["creatorIdentifier"], "test");
    // Backup: <backups>/Doc.textbundle/<stamp>/assets/p.png.
    let backed: Vec<String> = tree(&e.backups);
    assert_eq!(backed.len(), 1);
    assert!(backed[0].starts_with("Doc.textbundle/"), "{backed:?}");
    assert!(backed[0].ends_with("/assets/p.png"), "{backed:?}");
}

#[test]
fn html_and_reference_images_keep_their_assets() {
    let e = env();
    let root = e.dir.path().join("Doc.textbundle");
    make_bundle(&root);
    fs::write(root.join("assets/q.png"), b"Q").unwrap();
    fs::write(root.join("assets/r s.png"), b"R").unwrap();
    let mut s = open(&e.p, 1, &root);
    set_text(
        &mut s,
        "<img src=\"assets/q.png\">\n\n![r][r]\n\n[r]: ./assets/r%20s.png\n",
    );
    e.p.save(&mut s).unwrap();
    assert_eq!(
        tree(&root),
        ["assets/q.png", "assets/r s.png", "info.json", "text.md"]
    );
}

#[test]
fn bundle_external_change_is_detected_on_the_body() {
    let e = env();
    let root = e.dir.path().join("Doc.textbundle");
    make_bundle(&root);
    let mut s = open(&e.p, 1, &root);
    assert_eq!(e.p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));
    // Our own save is not an external change.
    append(&mut s, "x\n");
    e.p.save(&mut s).unwrap();
    assert_eq!(e.p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));
    // Another program rewrites the body.
    fs::write(root.join("text.md"), "changed elsewhere\n").unwrap();
    let ExternalChange::Modified(reload) = e.p.check_external(&s, &opts()).unwrap() else {
        panic!("expected a modification");
    };
    s.apply_reload(*reload, false, 0).unwrap();
    assert_eq!(s.document().text(), "changed elsewhere\n");
    // The document path is still the container.
    assert_eq!(
        s.document().path().unwrap().file_name().unwrap(),
        "Doc.textbundle"
    );
    assert!(s.container().is_some());
    // Autosave never overwrites an external change of the body.
    append(&mut s, "mine\n");
    fs::write(root.join("text.md"), "again\n").unwrap();
    assert!(matches!(
        e.p.autosave(&mut s, true),
        sumi_persist::AutosaveOutcome::DiskChanged(DiskStatus::Modified)
    ));
    assert_eq!(fs::read_to_string(root.join("text.md")).unwrap(), "again\n");
    // Deleting the container is reported as deleted.
    fs::remove_dir_all(&root).unwrap();
    assert!(matches!(
        e.p.check_external(&s, &opts()).unwrap(),
        ExternalChange::Deleted
    ));
}

fn make_zip(path: &Path, members: &[(&str, &[u8])]) {
    let mut w = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    for (name, bytes) in members {
        if name.ends_with('/') {
            w.add_directory(*name, o).unwrap();
        } else {
            w.start_file(*name, o).unwrap();
            w.write_all(bytes).unwrap();
        }
    }
    w.finish().unwrap();
}

fn zip_read(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut a = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut out: Vec<(String, Vec<u8>)> = (0..a.len())
        .map(|i| {
            let mut m = a.by_index(i).unwrap();
            let mut bytes = Vec::new();
            m.read_to_end(&mut bytes).unwrap();
            (m.name().unwrap().into_owned(), bytes)
        })
        .collect();
    out.sort();
    out
}

#[test]
fn textpack_round_trip_keeps_other_members_and_cleans_up() {
    let e = env();
    let pack = e.dir.path().join("Doc.textpack");
    make_zip(
        &pack,
        &[
            ("Doc.textbundle/", b""),
            ("Doc.textbundle/info.json", b"{\"version\":2}"),
            ("Doc.textbundle/text.md", b"# P\n\n![a](assets/a.png)\n"),
            ("Doc.textbundle/assets/a.png", b"A"),
            ("Doc.textbundle/extra/notes.txt", b"N"),
        ],
    );
    let mut s = open(&e.p, 1, &pack);
    assert_eq!(s.document().text(), "# P\n\n![a](assets/a.png)\n");
    assert_eq!(
        s.document().path().unwrap().file_name().unwrap(),
        "Doc.textpack"
    );
    let c = s.container().unwrap().clone();
    assert_eq!(c.format(), ContainerFormat::TextPack);
    // Extracted under the managed temporary root; attachments resolve there.
    let root = s.resource_root().unwrap().to_path_buf();
    assert!(root.starts_with(&e.temp_root), "{root:?}");
    assert!(root.join("assets/a.png").is_file());
    // Never reported as externally modified.
    fs::write(&pack, b"garbage").unwrap();
    assert_eq!(e.p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));
    assert!(matches!(
        e.p.check_external(&s, &opts()).unwrap(),
        ExternalChange::Unchanged
    ));
    append(&mut s, "edited\n");
    e.p.save(&mut s).unwrap();
    assert!(!s.document().is_dirty());
    let members = zip_read(&pack);
    let names: Vec<&str> = members.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "Doc.textbundle/",
            "Doc.textbundle/assets/",
            "Doc.textbundle/assets/a.png",
            "Doc.textbundle/extra/",
            "Doc.textbundle/extra/notes.txt",
            "Doc.textbundle/info.json",
            "Doc.textbundle/text.md",
        ]
    );
    let body = &members
        .iter()
        .find(|(n, _)| n.ends_with("text.md"))
        .unwrap()
        .1;
    assert_eq!(body, b"# P\n\n![a](assets/a.png)\nedited\n");
    // The baseline is the archive as written.
    assert_eq!(
        s.baseline().unwrap().byte_hash,
        sumi_persist::ContentHash::of(&fs::read(&pack).unwrap())
    );
    // Dropping the last session clone removes the working directory.
    let extract_dir = root.parent().unwrap().to_path_buf();
    drop(c);
    drop(s);
    assert!(!extract_dir.exists(), "{extract_dir:?}");
}

#[test]
fn textpack_unreferenced_asset_is_removed_from_the_archive() {
    let e = env();
    let pack = e.dir.path().join("Doc.textpack");
    make_zip(
        &pack,
        &[
            ("text.md", b"![a](assets/a.png)\n"),
            ("assets/a.png", b"A"),
            ("assets/b.png", b"B"),
        ],
    );
    let mut s = open(&e.p, 1, &pack);
    append(&mut s, "x\n");
    e.p.save(&mut s).unwrap();
    let names: Vec<String> = zip_read(&pack).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["assets/", "assets/a.png", "info.json", "text.md"]);
    assert_eq!(tree(&e.backups).len(), 1);
}

#[test]
fn unsafe_textpack_fails_to_open_and_leaves_nothing() {
    let e = env();
    let pack = e.dir.path().join("Bad.textpack");
    make_zip(&pack, &[("text.md", b"x"), ("../evil.md", b"e")]);
    let err =
        e.p.open(DocumentId(1), &pack, &opts(), EditSettings::default())
            .unwrap_err();
    assert_eq!(err.code(), "workspace.bundle.unsafeMember");
    assert!(!e.dir.path().join("evil.md").exists());
    let left: Vec<String> = tree(&e.temp_root)
        .into_iter()
        .filter(|n| !n.starts_with(".sumi-temp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn save_as_converts_between_files_and_containers() {
    let e = env();
    let md = e.dir.path().join("a.md");
    fs::create_dir_all(e.dir.path().join("assets")).unwrap();
    fs::write(e.dir.path().join("assets/i.png"), b"I").unwrap();
    fs::write(&md, "![i](assets/i.png)\n").unwrap();
    let mut s = open(&e.p, 1, &md);
    assert!(s.container().is_none());

    // Plain file → new bundle: the referenced image comes along.
    let bundle = e.dir.path().join("B.textbundle");
    e.p.save_as(&mut s, &bundle).unwrap();
    assert_eq!(s.container().unwrap().format(), ContainerFormat::TextBundle);
    assert_eq!(tree(&bundle), ["assets/i.png", "info.json", "text.md"]);
    assert_eq!(
        fs::read_to_string(bundle.join("text.md")).unwrap(),
        "![i](assets/i.png)\n"
    );

    // Bundle → new pack.
    let pack = e.dir.path().join("C.textpack");
    e.p.save_as(&mut s, &pack).unwrap();
    assert_eq!(s.container().unwrap().format(), ContainerFormat::TextPack);
    let names: Vec<String> = zip_read(&pack).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["assets/", "assets/i.png", "info.json", "text.md"]);

    // Pack → plain file leaves the container and frees the working copy.
    let work = s.resource_root().unwrap().to_path_buf();
    let plain = e.dir.path().join("d.md");
    e.p.save_as(&mut s, &plain).unwrap();
    assert!(s.container().is_none());
    assert_eq!(fs::read_to_string(&plain).unwrap(), "![i](assets/i.png)\n");
    assert!(!work.exists());
}

/// Moving an open bundle: the next save goes to the new location.
#[test]
fn relocated_bundle_saves_inside_the_new_folder() {
    let env = env();
    let from = env.dir.path().join("note.textbundle");
    make_bundle(&from);
    let mut s = open(&env.p, 1, &from);
    let to = env.dir.path().join("moved.textbundle");
    fs::rename(&from, &to).unwrap();
    s.relocate(to.clone());
    set_text(&mut s, "After the move\n");
    env.p.save(&mut s).unwrap();
    assert!(!from.exists());
    let body = s.text_source().unwrap().to_path_buf();
    assert!(body.starts_with(&to));
    assert!(
        fs::read_to_string(body)
            .unwrap()
            .contains("After the move")
    );
    assert_eq!(s.document().path(), Some(&to));
}
