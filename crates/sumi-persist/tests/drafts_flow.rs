//! Draft backup, crash safety, recovery after an abnormal exit and close
//! decisions (`docs/design/workspace.md#draft-backup-scheduling`,
//! `#draft-recovery`, `#close-quit`; acceptance F10, F11, F12, F16, F17,
//! F18; fault injection for draft backup and recovery).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{FaultFs, NOW_MS, append, meta, open, temp_files};
use pretty_assertions::assert_eq;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use sumi_config::{AppDirs, Preferences};
use sumi_document::{DocumentId, EditSettings};
use sumi_persist::{
    CloseAction, CloseDecision, DRAFT_MANIFEST_FILE, DraftStatus, DraftStore, DraftWrite,
    Persistence, SaveChoice, Session, StdFs, close_action, close_decision, settle_draft,
};
use sumi_text::LineEnding;

fn store(dir: &Path) -> DraftStore {
    DraftStore::open(StdFs, dir).unwrap().0
}

#[test]
fn f12_drafts_live_in_the_user_data_drafts_directory() {
    let root = tempfile::tempdir().unwrap();
    let dirs = AppDirs::at(root.path());
    let (store, startup) = DraftStore::system(&dirs).unwrap();
    assert_eq!(store.dir(), dirs.drafts());
    assert!(dirs.drafts().is_dir());
    assert_eq!(startup.recoverable, 0);
    assert_eq!(store.launch(), 1);
    assert!(dirs.drafts().join(DRAFT_MANIFEST_FILE).is_file());
}

#[test]
fn backup_writes_date_filename_draft_with_metadata() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("note.md");
    fs::write(&path, "a\r\nb\r\n").unwrap();
    let p = Persistence::new();
    let drafts = store(drafts_dir.path());

    let mut s = open(&p, 1, &path);
    // Clean document without a draft: nothing to protect.
    assert_eq!(drafts.backup(&s, &meta()).unwrap(), DraftWrite::NotNeeded);
    append(&mut s, "c");
    let written = drafts.backup(&s, &meta()).unwrap();
    let draft = drafts_dir.path().join("2026-12-04-note.md");
    assert_eq!(written, DraftWrite::Written(draft.clone()));
    // UTF-8 with the document's line endings.
    assert_eq!(fs::read(&draft).unwrap(), b"a\r\nb\r\nc");
    // The file on disk is untouched.
    assert_eq!(fs::read(&path).unwrap(), b"a\r\nb\r\n");

    let entry = drafts.entry(DocumentId(1)).unwrap();
    assert_eq!(entry.file, "2026-12-04-note.md");
    assert_eq!(
        entry.source_path.as_deref(),
        s.document().path().map(|p| p.as_path())
    );
    assert_eq!(entry.encoding, "UTF-8");
    assert!(!entry.bom);
    assert_eq!(entry.line_ending, "crlf");
    assert!(entry.dirty);
    assert_eq!(entry.scroll, meta().scroll);
    assert_eq!(entry.revision, s.document().revision());
    assert_eq!(entry.written_at_ms, Some(NOW_MS));
    assert_eq!(entry.status, DraftStatus::Active);

    // Same revision: left alone.
    assert_eq!(drafts.backup(&s, &meta()).unwrap(), DraftWrite::Unchanged);
    append(&mut s, "d");
    assert_eq!(
        drafts.backup(&s, &meta()).unwrap(),
        DraftWrite::Written(draft.clone())
    );
    assert_eq!(fs::read(&draft).unwrap(), b"a\r\nb\r\ncd");
    assert!(temp_files(drafts_dir.path()).is_empty());
}

#[test]
fn draft_names_never_collide() {
    let drafts_dir = tempfile::tempdir().unwrap();
    // A file the manifest does not know about (e.g. an orphan) is never reused.
    fs::write(drafts_dir.path().join("2026-12-04-Untitled.md"), "orphan").unwrap();
    let drafts = store(drafts_dir.path());
    let prefs = Preferences::default();
    let mut a = Session::untitled(DocumentId(1), &prefs, EditSettings::default());
    let mut b = Session::untitled(DocumentId(2), &prefs, EditSettings::default());
    append(&mut a, "A");
    append(&mut b, "B");
    drafts.backup(&a, &meta()).unwrap();
    drafts.backup(&b, &meta()).unwrap();
    assert_eq!(
        drafts.entry(DocumentId(1)).unwrap().file,
        "2026-12-04-Untitled (2).md"
    );
    assert_eq!(
        drafts.entry(DocumentId(2)).unwrap().file,
        "2026-12-04-Untitled (3).md"
    );
    assert_eq!(
        fs::read_to_string(drafts_dir.path().join("2026-12-04-Untitled.md")).unwrap(),
        "orphan"
    );
}

#[test]
fn composition_is_not_part_of_the_backup() {
    let drafts_dir = tempfile::tempdir().unwrap();
    let drafts = store(drafts_dir.path());
    let prefs = Preferences::default();
    let mut s = Session::untitled(DocumentId(1), &prefs, EditSettings::default());
    append(&mut s, "committed");
    // The composition text lives in the view until committed; the backup
    // protects the last committed text.
    s.document_mut().set_composing(true);
    let DraftWrite::Written(path) = drafts.backup(&s, &meta()).unwrap() else {
        panic!("expected a draft");
    };
    assert_eq!(fs::read_to_string(path).unwrap(), "committed");
}

#[test]
fn f11_abnormal_exit_leaves_recoverable_drafts() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("note.md");
    fs::write(&path, "disk\n").unwrap();
    let p = Persistence::new();
    let source = {
        let drafts = store(drafts_dir.path());
        let mut s = open(&p, 7, &path);
        append(&mut s, "unsaved");
        drafts.backup(&s, &meta()).unwrap();
        // The process dies: no close, no settle.
        s.document().path().cloned()
    };

    let (drafts, startup) = DraftStore::open(StdFs, drafts_dir.path()).unwrap();
    assert_eq!(drafts.launch(), 2);
    assert_eq!(startup.recoverable, 1);
    let list = drafts.recoverable();
    assert_eq!(list.len(), 1);
    let entry = &list[0];
    assert_eq!(entry.launch, 1);
    assert_eq!(entry.document, 7);

    let recovered = drafts
        .recover(entry, DocumentId(1), EditSettings::default(), 0)
        .unwrap();
    let s = &recovered.session;
    // Opens as an unsaved untitled document; never overwrites the original.
    assert_eq!(s.document().text(), "disk\nunsaved");
    assert!(s.document().is_dirty());
    assert!(s.document().path().is_none());
    assert!(!s.document().history().can_undo());
    assert_eq!(recovered.original_path, source);
    assert_eq!(recovered.scroll, meta().scroll);
    assert_eq!(fs::read(&path).unwrap(), b"disk\n");

    // Recovered drafts are not offered again but stay in the folder.
    drop(drafts);
    let drafts = store(drafts_dir.path());
    assert!(drafts.recoverable().is_empty());
    let kept = drafts.entries();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].status, DraftStatus::Kept);
    assert!(drafts.path_of(&kept[0]).is_file());
}

#[test]
fn recovered_draft_keeps_format_and_is_never_autosaved() {
    let drafts_dir = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("crlf.md");
    fs::write(&path, "x\r\n").unwrap();
    let p = Persistence::new();
    {
        let drafts = store(drafts_dir.path());
        let mut s = open(&p, 1, &path);
        s.document_mut().set_insert_final_newline(true);
        append(&mut s, "y");
        drafts.backup(&s, &meta()).unwrap();
    }
    let drafts = store(drafts_dir.path());
    let entry = drafts.recoverable().remove(0);
    let mut r = drafts
        .recover(&entry, DocumentId(2), EditSettings::default(), 0)
        .unwrap();
    let doc = r.session.document();
    assert_eq!(doc.text(), "x\ny");
    assert_eq!(doc.format().line_endings.dominant(), LineEnding::Crlf);
    assert!(doc.insert_final_newline());
    let outcome = p.autosave(&mut r.session, true);
    assert!(matches!(outcome, sumi_persist::AutosaveOutcome::Untitled));
    assert_eq!(fs::read(&path).unwrap(), b"x\r\n");
}

#[test]
fn f17_only_the_last_window_asks() {
    let prefs = Preferences::default();
    let mut s = Session::untitled(DocumentId(1), &prefs, EditSettings::default());
    // A never-edited blank untitled document closes directly.
    assert_eq!(close_decision(&s, false), CloseDecision::Close);
    append(&mut s, "x");
    assert_eq!(close_decision(&s, true), CloseDecision::Close);
    assert_eq!(close_decision(&s, false), CloseDecision::AskSave);
    assert_eq!(close_action(&s, SaveChoice::Save), CloseAction::SaveAs);
    assert_eq!(close_action(&s, SaveChoice::DontSave), CloseAction::Discard);
    assert_eq!(close_action(&s, SaveChoice::Cancel), CloseAction::Abort);
}

#[test]
fn f16_edits_during_the_close_save_ask_again() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    assert_eq!(close_decision(&s, false), CloseDecision::AskSave);
    assert_eq!(close_action(&s, SaveChoice::Save), CloseAction::Save);

    let job = s.prepare_save(None).unwrap();
    append(&mut s, "c"); // typed while the save runs
    let receipt = p.write(&job).unwrap();
    s.complete_save(receipt).unwrap();
    assert_eq!(close_decision(&s, false), CloseDecision::AskSave);

    p.save(&mut s).unwrap();
    assert_eq!(close_decision(&s, false), CloseDecision::Close);
}

#[test]
fn f18_dont_save_keeps_disk_and_draft() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "disk").unwrap();
    let p = Persistence::new();
    let drafts = store(drafts_dir.path());
    let mut s = open(&p, 1, &path);
    append(&mut s, " v1");
    drafts.backup(&s, &meta()).unwrap();
    append(&mut s, " v2"); // newer than the last scheduled backup

    assert_eq!(close_decision(&s, false), CloseDecision::AskSave);
    assert_eq!(close_action(&s, SaveChoice::DontSave), CloseAction::Discard);
    let kept = settle_draft(&drafts, &s, &meta()).unwrap().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"disk");
    assert_eq!(fs::read_to_string(&kept).unwrap(), "disk v1 v2");

    // Next launch: still in the folder for "Recover Unsaved Drafts", but not
    // an abnormal-exit draft.
    drop(drafts);
    let drafts = store(drafts_dir.path());
    assert!(drafts.recoverable().is_empty());
    assert_eq!(drafts.entries()[0].status, DraftStatus::Kept);
    assert!(kept.is_file());
}

#[test]
fn clean_close_discards_the_draft() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let drafts = store(drafts_dir.path());
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    let DraftWrite::Written(draft) = drafts.backup(&s, &meta()).unwrap() else {
        panic!("expected a draft");
    };
    p.save(&mut s).unwrap();
    assert_eq!(close_decision(&s, false), CloseDecision::Close);
    assert_eq!(settle_draft(&drafts, &s, &meta()).unwrap(), None);
    assert!(!draft.exists());
    assert!(drafts.entries().is_empty());
    // Idempotent.
    drafts.discard(DocumentId(1)).unwrap();
}

#[test]
fn corrupt_manifest_is_moved_aside_without_touching_drafts() {
    let drafts_dir = tempfile::tempdir().unwrap();
    fs::write(drafts_dir.path().join(DRAFT_MANIFEST_FILE), b"{not json").unwrap();
    fs::write(drafts_dir.path().join("2026-12-01-old.md"), "old").unwrap();
    let (drafts, startup) = DraftStore::open(StdFs, drafts_dir.path()).unwrap();
    assert!(startup.manifest_reset);
    assert!(drafts.entries().is_empty());
    assert_eq!(
        fs::read(drafts_dir.path().join(".sumi-drafts.json.corrupt")).unwrap(),
        b"{not json"
    );
    assert_eq!(
        fs::read_to_string(drafts_dir.path().join("2026-12-01-old.md")).unwrap(),
        "old"
    );
}

// ----- fault injection -----------------------------------------------------

fn dirty_untitled(id: u64, text: &str) -> Session {
    let mut s = Session::untitled(
        DocumentId(id),
        &Preferences::default(),
        EditSettings::default(),
    );
    append(&mut s, text);
    s
}

#[test]
fn failing_draft_write_keeps_previous_backup() {
    let drafts_dir = tempfile::tempdir().unwrap();
    let fs_ = FaultFs::shared();
    let drafts = DraftStore::open(fs_.clone(), drafts_dir.path()).unwrap().0;
    let mut s = dirty_untitled(1, "v1");
    let DraftWrite::Written(draft) = drafts.backup(&s, &meta()).unwrap() else {
        panic!("expected a draft");
    };
    append(&mut s, " v2");
    fs_.set(|f| f.fail_write_file = Some((".~2026".into(), io::ErrorKind::StorageFull)));
    let err = drafts.backup(&s, &meta()).unwrap_err();
    assert_eq!(err.code(), "persist.disk_full");
    assert!(err.retryable());
    assert_eq!(fs::read_to_string(&draft).unwrap(), "v1");
    assert!(temp_files(drafts_dir.path()).is_empty());

    // The next scheduled backup succeeds.
    fs_.clear();
    drafts.backup(&s, &meta()).unwrap();
    assert_eq!(fs::read_to_string(&draft).unwrap(), "v1 v2");
}

#[test]
fn partial_draft_write_never_replaces_the_backup() {
    let drafts_dir = tempfile::tempdir().unwrap();
    let fs_ = FaultFs::shared();
    let drafts = DraftStore::open(fs_.clone(), drafts_dir.path()).unwrap().0;
    let mut s = dirty_untitled(1, "first version");
    let DraftWrite::Written(draft) = drafts.backup(&s, &meta()).unwrap() else {
        panic!("expected a draft");
    };
    append(&mut s, " and a much longer second version");
    fs_.set(|f| f.partial_write_file = Some(".~2026".into()));
    assert!(drafts.backup(&s, &meta()).is_err());
    assert_eq!(fs::read_to_string(&draft).unwrap(), "first version");
    assert!(temp_files(drafts_dir.path()).is_empty());
    // A partial manifest write does not corrupt the manifest either.
    fs_.set(|f| f.partial_write_file = Some(".sumi-drafts".into()));
    assert!(drafts.backup(&s, &meta()).is_err());
    drop(drafts);
    let (drafts, startup) = DraftStore::open(StdFs, drafts_dir.path()).unwrap();
    assert!(!startup.manifest_reset);
    assert_eq!(drafts.recoverable().len(), 1);
}

/// Kills the "process" after every possible number of file operations
/// during a backup and checks the next launch: the recoverable draft is
/// always a complete version, never a mix, and no temporary file survives.
#[test]
fn crash_mid_backup_leaves_a_complete_version() {
    for first_backup in [true, false] {
        for crash_at in 0..8 {
            let drafts_dir = tempfile::tempdir().unwrap();
            let fs_ = FaultFs::shared();
            let v1 = "version one";
            let v2 = "version one, longer now";
            let result = {
                let drafts = DraftStore::open(fs_.clone(), drafts_dir.path()).unwrap().0;
                let mut s = dirty_untitled(1, v1);
                if !first_backup {
                    drafts.backup(&s, &meta()).unwrap();
                    append(&mut s, &v2[v1.len()..]);
                }
                fs_.set(|f| f.crash_after = Some(crash_at));
                let result = drafts.backup(&s, &meta());
                // The process is gone: nothing else runs.
                result.is_ok()
            };
            let (drafts, startup) = DraftStore::open(Arc::new(StdFs), drafts_dir.path()).unwrap();
            assert!(!startup.manifest_reset);
            assert!(
                temp_files(drafts_dir.path()).is_empty(),
                "crash at {crash_at}"
            );
            let list = drafts.recoverable();
            let expected_new = if first_backup { v1 } else { v2 };
            match list.as_slice() {
                [] => {
                    assert!(first_backup && !result, "crash at {crash_at}: draft lost");
                    // Nothing complete was written either.
                    let drafts_on_disk = fs::read_dir(drafts_dir.path())
                        .unwrap()
                        .filter(|e| {
                            e.as_ref()
                                .unwrap()
                                .file_name()
                                .to_string_lossy()
                                .ends_with(".md")
                        })
                        .count();
                    assert_eq!(drafts_on_disk, 0, "crash at {crash_at}: unlisted draft");
                }
                [entry] => {
                    let text = drafts.read(entry).unwrap();
                    if result {
                        assert_eq!(text, expected_new, "crash at {crash_at}");
                    } else {
                        assert!(
                            text == v1 || text == expected_new,
                            "crash at {crash_at}: torn draft {text:?}"
                        );
                    }
                }
                more => panic!("crash at {crash_at}: {} drafts", more.len()),
            }
            if !first_backup {
                assert_eq!(list.len(), 1, "crash at {crash_at}: previous backup lost");
            }
        }
    }
}
