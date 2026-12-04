//! Autosave, the scheduled save-then-backup task and external modification
//! (`docs/design/workspace.md#autosave`, `#external-modification`;
//! acceptance F08, F09, T04; fault injection for autosave and disk changes).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{FaultFs, append, meta, open, opts, temp_files};
use pretty_assertions::assert_eq;
use std::fs;
use std::io;
use sumi_config::Preferences;
use sumi_document::{DocumentId, EditSettings, Origin, Selection};
use sumi_persist::{
    AutosaveOutcome, BackupScheduler, DiskStatus, DraftStore, DraftWrite, ExternalChange,
    PersistError, Persistence, ReloadPolicy, ReloadResult, Session, StdFs, autosave_enabled,
    save_on_switch,
};

fn drafts(dir: &std::path::Path) -> DraftStore {
    DraftStore::open(StdFs, dir).unwrap().0
}

#[test]
fn autosave_preferences() {
    let mut prefs = Preferences::default();
    assert!(!autosave_enabled(&prefs));
    assert!(!save_on_switch(&prefs));
    prefs.file.auto_save = true;
    assert!(autosave_enabled(&prefs));
    // Forced on while autosave is on.
    assert!(save_on_switch(&prefs));
}

#[test]
fn scheduled_task_saves_then_backs_up() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let store = drafts(drafts_dir.path());
    let mut s = open(&p, 1, &path);
    let mut sched = BackupScheduler::new(DocumentId(1), s.document().epoch(), 0);

    append(&mut s, "b");
    sched.on_change(0);
    assert_eq!(sched.poll(1_000), None);
    let task = sched.on_idle(1_050).unwrap();
    let report = p
        .run_backup_task(&task, &mut s, &store, true, &meta())
        .unwrap();
    assert!(matches!(report.autosave, AutosaveOutcome::Saved));
    // Saved first, so nothing unsaved is left to back up.
    assert!(matches!(report.draft, Ok(DraftWrite::NotNeeded)));
    assert_eq!(fs::read(&path).unwrap(), b"ab");
    assert!(!s.document().is_dirty());
    assert!(temp_files(docs.path()).is_empty());

    // With an existing draft (backed up while autosave was off), the draft
    // records the state after the save.
    append(&mut s, "c");
    sched.on_change(2_000);
    let task = sched.poll(12_000).unwrap();
    p.run_backup_task(&task, &mut s, &store, false, &meta())
        .unwrap();
    assert!(store.entry(DocumentId(1)).unwrap().dirty);
    append(&mut s, "d");
    sched.on_change(13_000);
    let task = sched.poll(23_000).unwrap();
    let report = p
        .run_backup_task(&task, &mut s, &store, true, &meta())
        .unwrap();
    assert!(matches!(report.autosave, AutosaveOutcome::Saved));
    let Ok(DraftWrite::Written(draft)) = report.draft else {
        panic!("expected a draft update");
    };
    assert_eq!(fs::read(&path).unwrap(), b"abcd");
    assert_eq!(fs::read(draft).unwrap(), b"abcd");
    assert!(!store.entry(DocumentId(1)).unwrap().dirty);
}

#[test]
fn autosave_off_only_backs_up() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let store = drafts(drafts_dir.path());
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    let task = periodic_task(&s);
    let report = p
        .run_backup_task(&task, &mut s, &store, false, &meta())
        .unwrap();
    assert!(matches!(report.autosave, AutosaveOutcome::Off));
    assert!(matches!(report.draft, Ok(DraftWrite::Written(_))));
    assert_eq!(fs::read(&path).unwrap(), b"a");
    assert!(s.document().is_dirty());
}

#[test]
fn autosave_never_saves_untitled_documents() {
    let drafts_dir = tempfile::tempdir().unwrap();
    let p = Persistence::new();
    let store = drafts(drafts_dir.path());
    let mut s = Session::untitled(
        DocumentId(1),
        &Preferences::default(),
        EditSettings::default(),
    );
    append(&mut s, "x");
    let task = periodic_task(&s);
    let report = p
        .run_backup_task(&task, &mut s, &store, true, &meta())
        .unwrap();
    assert!(matches!(report.autosave, AutosaveOutcome::Untitled));
    assert!(matches!(report.draft, Ok(DraftWrite::Written(_))));
    assert!(s.document().is_dirty());
    assert!(s.document().path().is_none());
}

#[test]
fn autosave_waits_for_composition() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    s.document_mut().set_composing(true);
    assert!(matches!(
        p.autosave(&mut s, true),
        AutosaveOutcome::Deferred
    ));
    assert_eq!(fs::read(&path).unwrap(), b"a");
    s.document_mut().set_composing(false);
    assert!(matches!(p.autosave(&mut s, true), AutosaveOutcome::Saved));
    assert!(matches!(p.autosave(&mut s, true), AutosaveOutcome::Clean));
}

#[test]
fn t04_stale_task_never_writes_the_new_document_to_the_old_path() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let old = docs.path().join("old.md");
    let new = docs.path().join("new.md");
    fs::write(&old, "old").unwrap();
    fs::write(&new, "new").unwrap();
    let p = Persistence::new();
    let store = drafts(drafts_dir.path());

    let mut a = open(&p, 1, &old);
    let mut sched = BackupScheduler::new(DocumentId(1), a.document().epoch(), 0);
    append(&mut a, "A");
    sched.on_change(0);
    assert_eq!(sched.poll(1_000), None); // outer callback fired
    // Before the idle callback runs, the window switches to another document.
    let mut b = open(&p, 2, &new);
    append(&mut b, "B");
    let stale = sched.poll(10_000).unwrap(); // the old idle task fires anyway
    let err = p
        .run_backup_task(&stale, &mut b, &store, true, &meta())
        .unwrap_err();
    assert_eq!(err.code(), "persist.stale_job");
    assert_eq!(fs::read(&old).unwrap(), b"old");
    assert_eq!(fs::read(&new).unwrap(), b"new");
    assert!(store.entries().is_empty());
    assert!(b.document().is_dirty());

    // The switch rebinds the scheduler; the next task belongs to B.
    sched.rebind(DocumentId(2), b.document().epoch(), 10_000);
    sched.on_change(10_000);
    let task = sched.poll(20_000).unwrap();
    p.run_backup_task(&task, &mut b, &store, true, &meta())
        .unwrap();
    assert_eq!(fs::read(&new).unwrap(), b"newB");
    assert_eq!(fs::read(&old).unwrap(), b"old");
}

fn periodic_task(s: &Session) -> sumi_persist::BackupTask {
    let doc = s.document();
    let mut sched = BackupScheduler::new(doc.id(), doc.epoch(), 0);
    sched.poll(sumi_persist::PERIODIC_BACKUP_MS).unwrap()
}

// ----- fault injection -----------------------------------------------------

#[test]
fn f08_failed_autosave_keeps_unsaved_state_and_still_backs_up() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let fs_ = FaultFs::shared();
    let p = Persistence::with_fs(fs_.clone());
    let store = drafts(drafts_dir.path());
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    fs_.set(|f| f.fail_write_temp = Some(io::ErrorKind::StorageFull));

    let task = periodic_task(&s);
    let report = p
        .run_backup_task(&task, &mut s, &store, true, &meta())
        .unwrap();
    match report.autosave {
        AutosaveOutcome::Failed(e) => {
            assert_eq!(e.code(), "persist.disk_full");
            assert!(e.retryable());
        }
        other => panic!("unexpected {other:?}"),
    }
    let Ok(DraftWrite::Written(draft)) = report.draft else {
        panic!("backup must still run");
    };
    assert_eq!(fs::read_to_string(draft).unwrap(), "ab");
    assert_eq!(fs::read(&path).unwrap(), b"a");
    assert!(s.document().is_dirty());
    assert!(temp_files(docs.path()).is_empty());
}

#[test]
fn f08_failed_replace_during_autosave_keeps_the_temp_copy() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let fs_ = FaultFs::shared();
    let p = Persistence::with_fs(fs_.clone());
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    fs_.set(|f| f.fail_replace = Some(("a.md".into(), io::ErrorKind::PermissionDenied)));
    let AutosaveOutcome::Failed(err) = p.autosave(&mut s, true) else {
        panic!("expected a failure");
    };
    assert_eq!(err.code(), "persist.permission_denied");
    let kept = err.kept_temp().unwrap().to_path_buf();
    assert_eq!(fs::read(&kept).unwrap(), b"ab");
    assert_eq!(fs::read(&path).unwrap(), b"a");
    assert!(s.document().is_dirty());
}

#[test]
fn autosave_does_not_overwrite_an_external_change() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    fs::write(&path, "external").unwrap();
    assert!(matches!(
        p.autosave(&mut s, true),
        AutosaveOutcome::DiskChanged(DiskStatus::Modified)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"external");
    assert!(s.document().is_dirty());

    // Deleted externally: autosave does not resurrect the file; an explicit
    // save recreates it.
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        p.autosave(&mut s, true),
        AutosaveOutcome::DiskChanged(DiskStatus::Missing)
    ));
    assert!(!path.exists());
}

#[test]
fn disk_changed_during_autosave_is_not_overwritten() {
    let docs = tempfile::tempdir().unwrap();
    let drafts_dir = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let fs_ = FaultFs::shared();
    let p = Persistence::with_fs(fs_.clone());
    let store = drafts(drafts_dir.path());
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    // Another program writes the file while the temporary copy is written.
    let target = path.clone();
    fs_.set(|f| {
        f.during_write_temp = Some(Box::new(move || {
            fs::write(&target, "external edit").unwrap();
        }));
    });
    let task = periodic_task(&s);
    let report = p
        .run_backup_task(&task, &mut s, &store, true, &meta())
        .unwrap();
    assert!(matches!(
        report.autosave,
        AutosaveOutcome::DiskChanged(DiskStatus::Modified)
    ));
    assert!(matches!(report.draft, Ok(DraftWrite::Written(_))));
    assert_eq!(fs::read(&path).unwrap(), b"external edit");
    assert!(temp_files(docs.path()).is_empty());
    assert!(s.document().is_dirty());
    assert_eq!(s.document().text(), "ab");

    // The watcher event then leads to the confirmation (unsaved content).
    fs_.clear();
    let ExternalChange::Modified(reload) = p.check_external(&s, &opts()).unwrap() else {
        panic!("expected a modification");
    };
    assert_eq!(reload.policy, ReloadPolicy::Ask);
}

// ----- external modification (F09) ------------------------------------------

#[test]
fn f09_clean_document_reloads_silently_and_undoably() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "one\ntwo\n").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    s.document_mut().set_selection(Selection::caret(6)); // inside "two"

    fs::write(&path, "zero\none\ntwo\n").unwrap();
    let ExternalChange::Modified(reload) = p.check_external(&s, &opts()).unwrap() else {
        panic!("expected a modification");
    };
    assert_eq!(reload.policy, ReloadPolicy::Silent);
    let epoch = s.document().epoch();
    let ReloadResult::Reloaded(Some(event)) = s.apply_reload(*reload, false, 10).unwrap() else {
        panic!("expected a reload");
    };
    assert_eq!(event.origin, Origin::DiskReload);
    assert_eq!(s.document().text(), "zero\none\ntwo\n");
    assert!(!s.document().is_dirty());
    // A reload starts a new epoch (docs/design/document.md#core-records).
    assert_eq!(s.document().epoch(), epoch + 1);
    // Nearest mappable selection: still inside "two".
    assert_eq!(s.document().selection(), Selection::caret(11));
    assert_eq!(p.check_external(&s, &opts()).unwrap_kind(), "unchanged");

    // Edit → Undo reverts the reload; the old text is now unsaved.
    s.document_mut().undo();
    assert_eq!(s.document().text(), "one\ntwo\n");
    assert!(s.document().is_dirty());
    assert_eq!(fs::read(&path).unwrap(), b"zero\none\ntwo\n");
}

#[test]
fn f09_unsaved_document_asks_before_reloading() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    append(&mut s, " mine");
    fs::write(&path, "theirs").unwrap();

    let ExternalChange::Modified(reload) = p.check_external(&s, &opts()).unwrap() else {
        panic!("expected a modification");
    };
    assert_eq!(reload.policy, ReloadPolicy::Ask);
    // Applying without the user's confirmation never overwrites.
    let ReloadResult::NeedsConfirmation(reload) = s.apply_reload(*reload, false, 0).unwrap() else {
        panic!("expected a confirmation request");
    };
    assert_eq!(s.document().text(), "a mine");

    // "Keep current": no change, and the same disk content is not reported again.
    s.keep_current(&reload).unwrap();
    assert_eq!(s.document().text(), "a mine");
    assert!(s.document().is_dirty());
    assert_eq!(p.check_external(&s, &opts()).unwrap_kind(), "unchanged");

    // A later change, confirmed this time.
    fs::write(&path, "theirs v2").unwrap();
    let ExternalChange::Modified(reload) = p.check_external(&s, &opts()).unwrap() else {
        panic!("expected a modification");
    };
    assert!(matches!(
        s.apply_reload(*reload, true, 0).unwrap(),
        ReloadResult::Reloaded(Some(_))
    ));
    assert_eq!(s.document().text(), "theirs v2");
    assert!(!s.document().is_dirty());
    s.document_mut().undo();
    assert_eq!(s.document().text(), "a mine");
}

#[test]
fn typing_after_the_check_turns_a_silent_reload_into_a_question() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    fs::write(&path, "b").unwrap();
    let ExternalChange::Modified(reload) = p.check_external(&s, &opts()).unwrap() else {
        panic!("expected a modification");
    };
    assert_eq!(reload.policy, ReloadPolicy::Silent);
    append(&mut s, "x");
    let ReloadResult::NeedsConfirmation(reload) = s.apply_reload(*reload, false, 0).unwrap() else {
        panic!("expected a confirmation request");
    };
    assert_eq!(reload.policy, ReloadPolicy::Ask);
    assert_eq!(s.document().text(), "ax");
}

#[test]
fn own_saves_and_touches_are_not_external_modifications() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    append(&mut s, "b");
    p.save(&mut s).unwrap();
    assert_eq!(p.check_external(&s, &opts()).unwrap_kind(), "unchanged");
    // Same bytes rewritten (timestamp change only).
    fs::write(&path, "ab").unwrap();
    assert_eq!(p.check_external(&s, &opts()).unwrap_kind(), "unchanged");
}

#[test]
fn deleted_file_keeps_the_document_and_save_recreates_it() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    fs::remove_file(&path).unwrap();
    assert_eq!(p.check_external(&s, &opts()).unwrap_kind(), "deleted");
    assert_eq!(s.document().text(), "a");
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"a");
}

#[test]
fn reload_adopts_the_disk_format_byte_for_byte() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a\n").unwrap();
    let p = Persistence::new();
    let mut s = open(&p, 1, &path);
    fs::write(&path, "x\r\ny\nz\r\n").unwrap(); // mixed, CRLF dominant
    let reload = p.read_for_reload(&s, &opts()).unwrap(); // File → Reload from Disk
    s.apply_reload(reload, true, 0).unwrap();
    assert!(!s.document().is_dirty());
    append(&mut s, "w");
    p.save(&mut s).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"x\r\ny\nz\r\nw");
}

#[test]
fn reload_for_another_session_is_stale() {
    let docs = tempfile::tempdir().unwrap();
    let path = docs.path().join("a.md");
    fs::write(&path, "a").unwrap();
    let p = Persistence::new();
    let s1 = open(&p, 1, &path);
    let mut s2 = open(&p, 2, &path);
    let reload = p.read_for_reload(&s1, &opts()).unwrap();
    assert!(matches!(
        s2.apply_reload(reload, true, 0),
        Err(PersistError::StaleJob)
    ));
    let untitled = Session::untitled(
        DocumentId(3),
        &Preferences::default(),
        EditSettings::default(),
    );
    assert!(matches!(
        p.read_for_reload(&untitled, &opts()),
        Err(PersistError::NoPath)
    ));
    assert_eq!(
        p.check_external(&untitled, &opts()).unwrap_kind(),
        "unchanged"
    );
}

trait Kind {
    fn unwrap_kind(self) -> &'static str;
}

impl Kind for Result<ExternalChange, PersistError> {
    fn unwrap_kind(self) -> &'static str {
        match self.unwrap() {
            ExternalChange::Unchanged => "unchanged",
            ExternalChange::Deleted => "deleted",
            ExternalChange::Modified(_) => "modified",
        }
    }
}
