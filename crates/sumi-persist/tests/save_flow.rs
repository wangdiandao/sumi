//! Open / New / Save / Save As against real temporary directories
//! (`docs/design/workspace.md#explicit-save-flow`; acceptance D01, D02, D03,
//! F07, F08; vectors V29–V31, V36).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pretty_assertions::assert_eq;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use sumi_config::Preferences;
use sumi_config::prefs::LineEndingPref;
use sumi_document::{DocumentId, EditRequest, EditSettings, Origin, Selection, TextEdit};
use sumi_persist::{
    DiskStatus, FileStat, FileSystem, LARGE_FILE_BYTES, LoadOptions, LoadWarning, PersistError,
    Persistence, Session, StdFs,
};
use sumi_text::{LineEnding, TextEncoding, encode_text};

fn opts() -> LoadOptions {
    LoadOptions {
        encoding: None,
        fallback_line_ending: LineEnding::Lf,
    }
}

fn open(p: &Persistence<impl FileSystem>, path: &Path) -> Session {
    p.open(DocumentId(1), path, &opts(), EditSettings::default())
        .unwrap()
        .0
}

/// Appends `text` at the end of the document as one typing transaction.
fn append(session: &mut Session, text: &str) {
    let doc = session.document_mut();
    let end = doc.len();
    let new_end = end + text.chars().count();
    doc.apply(
        EditRequest {
            base_revision: doc.revision(),
            edits: vec![TextEdit::insert(end, text)],
            selection_after: Selection::caret(new_end),
            origin: Origin::Typing,
            merge: None,
            replaces_document: false,
        },
        0,
    )
    .unwrap();
}

fn temp_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(".~"))
        .collect()
}

#[test]
fn v29_d02_crlf_file_saves_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "# A\r\n\r\nB\r\n").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &path);
    assert_eq!(s.document().text(), "# A\n\nB\n");
    assert!(!s.document().is_dirty());
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"# A\r\n\r\nB\r\n");

    append(&mut s, "C");
    assert!(s.document().is_dirty());
    p.save(&mut s).unwrap();
    assert!(!s.document().is_dirty());
    assert_eq!(fs::read(&path).unwrap(), b"# A\r\n\r\nB\r\nC");
    assert!(temp_files(dir.path()).is_empty());
}

#[test]
fn v30_v31_final_newline_on_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "A").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &path);
    append(&mut s, "B");
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"AB");
    s.document_mut().set_insert_final_newline(true);
    assert!(s.document().is_dirty());
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"AB\n");
    assert!(!s.document().is_dirty());
}

#[test]
fn d03_bom_and_utf16_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let p = Persistence::new();

    let path = dir.path().join("bom.md");
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice("中文\n".as_bytes());
    fs::write(&path, &bytes).unwrap();
    let mut s = open(&p, &path);
    assert!(s.file_info().format.bom);
    append(&mut s, "x");
    p.save(&mut s).unwrap();
    bytes.push(b'x');
    assert_eq!(fs::read(&path).unwrap(), bytes);

    let path = dir.path().join("utf16.md");
    let bytes = encode_text("a\r\nb", TextEncoding::UTF16LE, true).unwrap();
    fs::write(&path, &bytes).unwrap();
    let mut s = open(&p, &path);
    assert_eq!(s.document().text(), "a\nb");
    assert_eq!(s.file_info().format.encoding, TextEncoding::UTF16LE);
    append(&mut s, "中");
    p.save(&mut s).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        encode_text("a\r\nb中", TextEncoding::UTF16LE, true).unwrap()
    );
}

#[test]
fn v36_reopen_with_gb18030_keeps_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gb.md");
    let gb = TextEncoding::for_label("gb18030").unwrap();
    fs::write(&path, encode_text("中文测试", gb, false).unwrap()).unwrap();
    let p = Persistence::new();
    let (mut s, warnings) = p
        .open(
            DocumentId(1),
            &path,
            &opts().with_encoding(Some(gb)),
            EditSettings::default(),
        )
        .unwrap();
    assert!(warnings.is_empty());
    assert_eq!(s.document().text(), "中文测试");
    append(&mut s, "！");
    p.save(&mut s).unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        encode_text("中文测试！", gb, false).unwrap()
    );
}

#[test]
fn d03_unencodable_character_fails_and_leaves_file_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("latin.md");
    fs::write(&path, b"caf\xE9").unwrap();
    let latin = TextEncoding::for_label("windows-1252").unwrap();
    let p = Persistence::new();
    let (mut s, _) = p
        .open(
            DocumentId(1),
            &path,
            &opts().with_encoding(Some(latin)),
            EditSettings::default(),
        )
        .unwrap();
    let baseline = s.baseline().cloned();
    append(&mut s, " 中");
    let err = p.save(&mut s).unwrap_err();
    assert_eq!(err.code(), "text.unencodable");
    assert!(!err.retryable());
    match &err {
        PersistError::Unencodable(e) => assert_eq!((e.offset, e.character), (5, '中')),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(fs::read(&path).unwrap(), b"caf\xE9");
    assert!(temp_files(dir.path()).is_empty());
    assert!(s.document().is_dirty());
    assert_eq!(s.baseline().cloned(), baseline);
}

/// Fails the atomic replace step once armed.
#[derive(Debug, Default)]
struct FailingReplace {
    fail: AtomicBool,
}

impl FileSystem for FailingReplace {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        StdFs.read(path)
    }
    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        StdFs.stat(path)
    }
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        StdFs.canonicalize(path)
    }
    fn check_writable(&self, path: &Path) -> io::Result<()> {
        StdFs.check_writable(path)
    }
    fn write_temp(
        &self,
        dir: &Path,
        prefix: &str,
        bytes: &[u8],
        permissions: Option<&fs::Permissions>,
    ) -> io::Result<PathBuf> {
        StdFs.write_temp(dir, prefix, bytes, permissions)
    }
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        } else {
            StdFs.replace(temp, target)
        }
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        StdFs.remove(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        StdFs.create_dir_all(path)
    }
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        StdFs.write_file(path, bytes)
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        StdFs.remove_dir(path)
    }
}

#[test]
fn f08_failed_replace_keeps_original_and_temp_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "old\n").unwrap();
    let p = Persistence::with_fs(FailingReplace::default());
    let mut s = open(&p, &path);
    append(&mut s, "new");
    p.fs().fail.store(true, Ordering::SeqCst);

    let err = p.save(&mut s).unwrap_err();
    assert_eq!(err.code(), "persist.disk_full");
    assert!(err.retryable());
    assert_eq!(fs::read(&path).unwrap(), b"old\n");
    assert!(s.document().is_dirty());
    let temps = temp_files(dir.path());
    assert_eq!(temps.len(), 1);
    // The kept path is canonical (`/private/var` on macOS, long names on Windows).
    assert_eq!(
        err.kept_temp().and_then(Path::file_name),
        temps[0].file_name()
    );
    assert!(
        temps[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".~note.md.")
    );
    assert_eq!(fs::read(&temps[0]).unwrap(), b"old\nnew");

    // Retry succeeds and clears the unsaved marker.
    p.fs().fail.store(false, Ordering::SeqCst);
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"old\nnew");
    assert!(!s.document().is_dirty());
}

#[test]
fn f07_edits_during_save_keep_document_dirty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &path);
    append(&mut s, "b");
    let job = s.prepare_save(None).unwrap();
    append(&mut s, "c"); // typed while the write runs
    let receipt = p.write(&job).unwrap();
    s.complete_save(receipt).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"ab");
    assert!(s.document().is_dirty());
    s.document_mut().undo();
    assert_eq!(s.document().text(), "ab");
    assert!(!s.document().is_dirty());
}

#[test]
fn stale_receipt_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let s1 = open(&p, &path);
    let mut s2 = p
        .open(DocumentId(2), &path, &opts(), EditSettings::default())
        .unwrap()
        .0;
    let receipt = p.write(&s1.prepare_save(None).unwrap()).unwrap();
    assert_eq!(
        s2.complete_save(receipt).unwrap_err().code(),
        "persist.stale_job"
    );
}

#[test]
fn composing_document_fails_the_save_barrier() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &path);
    s.document_mut().set_composing(true);
    let err = p.save(&mut s).unwrap_err();
    assert_eq!(err.code(), "persist.barrier_pending");
    assert!(temp_files(dir.path()).is_empty());
}

#[test]
fn d01_new_document_save_as_and_untitled_save() {
    let dir = tempfile::tempdir().unwrap();
    let p = Persistence::new();
    let mut prefs = Preferences::default();
    prefs.editor.default_line_ending = LineEndingPref::Crlf;
    let mut s = Session::untitled(DocumentId(1), &prefs, EditSettings::default());
    assert_eq!(s.file_info().canonical_path, None);
    assert!(s.baseline().is_none());
    assert_eq!(p.check_disk(&s).unwrap(), None);

    // Save of an untitled document asks for a path and changes nothing.
    let err = p.save(&mut s).unwrap_err();
    assert_eq!(err.code(), "persist.no_path");

    // An empty document saves as 0 bytes.
    let empty = dir.path().join("empty.md");
    p.save_as(&mut s, &empty).unwrap();
    assert_eq!(fs::read(&empty).unwrap(), b"");

    // New text uses the Preferences line ending.
    let mut s = Session::untitled(DocumentId(2), &prefs, EditSettings::default());
    append(&mut s, "a\nb");
    let name = sumi_persist::suggested_file_name("Untitled", &prefs);
    let target = dir.path().join(name);
    p.save_as(&mut s, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"a\r\nb");
    assert!(!s.document().is_dirty());
    let saved_path = s.document().path().unwrap().clone();
    assert_eq!(saved_path, StdFs.canonicalize(&target).unwrap());
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));
}

#[test]
fn save_as_moves_session_and_leaves_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.md");
    fs::write(&old, "x").unwrap();
    let new = dir.path().join("new.md");
    fs::write(&new, "to be overwritten").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &old);
    append(&mut s, "y");
    p.save_as(&mut s, &new).unwrap();
    assert_eq!(fs::read(&old).unwrap(), b"x");
    assert_eq!(fs::read(&new).unwrap(), b"xy");
    assert_eq!(
        s.document().path().unwrap(),
        &StdFs.canonicalize(&new).unwrap()
    );
    assert!(!s.document().is_dirty());

    let err = p.save_as(&mut s, dir.path()).unwrap_err();
    assert_eq!(err.code(), "persist.is_directory");
    let err = p
        .save_as(&mut s, &dir.path().join("missing").join("a.md"))
        .unwrap_err();
    assert_eq!(err.code(), "persist.not_found");
}

#[test]
fn read_only_file_fails_and_suggests_save_as() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ro.md");
    fs::write(&path, "a").unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&path, perms.clone()).unwrap();

    let p = Persistence::new();
    let mut s = open(&p, &path);
    assert!(s.file_info().read_only);
    append(&mut s, "b");
    let err = p.save(&mut s).unwrap_err();
    assert_eq!(err.code(), "persist.read_only");
    assert!(!err.retryable());
    assert_eq!(fs::read(&path).unwrap(), b"a");
    assert!(s.document().is_dirty());

    p.save_as(&mut s, &dir.path().join("copy.md")).unwrap();
    assert!(!s.file_info().read_only);

    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&path, perms).unwrap();
}

#[test]
fn disk_check_uses_content_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "abc").unwrap();
    let p = Persistence::new();
    let s = open(&p, &path);
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));

    // Same bytes rewritten (new timestamp): still unchanged.
    fs::write(&path, "abc").unwrap();
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));

    // Same size, different content.
    fs::write(&path, "abd").unwrap();
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Modified));

    fs::write(&path, "abcd").unwrap();
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Modified));

    fs::remove_file(&path).unwrap();
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Missing));
}

#[test]
fn deleted_file_is_recreated_on_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &path);
    fs::remove_file(&path).unwrap();
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"a");
    assert_eq!(p.check_disk(&s).unwrap(), Some(DiskStatus::Unchanged));
}

#[test]
fn load_warnings_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let p = Persistence::new();

    let big = dir.path().join("big.md");
    let size = usize::try_from(LARGE_FILE_BYTES).unwrap() + 1;
    fs::write(&big, vec![b'a'; size]).unwrap();
    let loaded = p.load(&big, &opts()).unwrap();
    assert_eq!(loaded.text.len(), size, "never truncated");
    assert_eq!(
        loaded.warnings,
        vec![LoadWarning::LargeFile { size: size as u64 }]
    );
    assert_eq!(loaded.warnings[0].code(), "persist.large_file");

    let bad = dir.path().join("bad.md");
    fs::write(&bad, b"ok \xFF\xFE").unwrap();
    let loaded = p
        .load(&bad, &opts().with_encoding(Some(TextEncoding::UTF8)))
        .unwrap();
    assert_eq!(loaded.warnings[0].code(), "persist.malformed_bytes");

    let err = p.load(&dir.path().join("none.md"), &opts()).unwrap_err();
    assert_eq!(err.code(), "persist.not_found");
    assert_eq!(err.message_key(), "persist.error.not_found");
    let err = p.load(dir.path(), &opts()).unwrap_err();
    assert_eq!(err.code(), "persist.is_directory");
}

#[cfg(unix)]
#[test]
fn existing_permissions_are_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "a").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let p = Persistence::new();
    let mut s = open(&p, &path);
    append(&mut s, "b");
    p.save(&mut s).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
}

/// Two windows show one file; the first saves. The second adopts the save
/// without writing: clean when it holds the saved text, and no outside
/// change is reported afterwards (`#same-document-synchronization`).
#[test]
fn second_window_adopts_a_save_made_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "A\n").unwrap();
    let p = Persistence::new();
    let mut first = open(&p, &path);
    let mut second = open(&p, &path);
    append(&mut first, "B");
    append(&mut second, "B");
    p.save(&mut first).unwrap();
    let baseline = first.baseline().unwrap().clone();
    let text = first.document().text().to_owned();
    assert!(second.adopt_save(baseline.clone(), &text));
    assert!(!second.document().is_dirty());
    assert_eq!(p.check_disk(&second).unwrap(), Some(DiskStatus::Unchanged));

    // A window that already diverged stays unsaved.
    let mut third = open(&p, &path);
    append(&mut third, "X");
    assert!(!third.adopt_save(baseline, &text));
    assert!(third.document().is_dirty());
}
