//! Manifest-based cleanup of temporary resources
//! (`docs/design/rendering.md#cancellation-cleanup`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pretty_assertions::assert_eq;
use std::fs;
use std::path::Path;
use sumi_config::AppDirs;
use sumi_persist::{StdFs, TEMP_MANIFEST_FILE, TempKind, TempRegistry};

#[test]
fn crash_leftovers_are_removed_at_next_launch_only_if_recorded() {
    let root = tempfile::tempdir().unwrap();
    let dirs = AppDirs::at(root.path());
    {
        let (reg, cleanup) = TempRegistry::system(&dirs).unwrap();
        assert_eq!(cleanup.removed, Vec::<std::path::PathBuf>::new());
        let job = reg.begin_job();
        let dir = reg
            .register(job, Path::new("pack-1"), TempKind::Dir)
            .unwrap();
        fs::create_dir(&dir).unwrap();
        let file = reg
            .register(job, Path::new("pack-1/body.md"), TempKind::File)
            .unwrap();
        fs::write(&file, "x").unwrap();
        // Unrecorded content inside a recorded directory.
        let keep = reg
            .register(job, Path::new("pack-1/sub"), TempKind::Dir)
            .unwrap();
        fs::create_dir(&keep).unwrap();
        fs::write(keep.join("unrecorded.png"), "img").unwrap();
        // The process crashes: no finish().
    }
    // A file nobody recorded.
    fs::write(dirs.temp().join("stranger.txt"), "mine").unwrap();

    let (reg, cleanup) = TempRegistry::system(&dirs).unwrap();
    let temp = dirs.temp();
    assert!(!temp.join("pack-1/body.md").exists());
    // Not recursive: the non-empty directories stay, and stay recorded.
    assert!(temp.join("pack-1/sub/unrecorded.png").is_file());
    assert_eq!(cleanup.kept.len(), 2);
    assert!(temp.join("stranger.txt").is_file());
    assert!(temp.join(TEMP_MANIFEST_FILE).is_file());

    // Once the stranger file is gone, the next cleanup finishes the job.
    fs::remove_file(temp.join("pack-1/sub/unrecorded.png")).unwrap();
    let cleanup = reg.sweep(&[]).unwrap();
    assert_eq!(cleanup.kept.len(), 0);
    assert!(!temp.join("pack-1").exists());
}

#[test]
fn finish_releases_one_job_and_is_idempotent() {
    let root = tempfile::tempdir().unwrap();
    let (reg, _) = TempRegistry::open(StdFs, root.path()).unwrap();
    let a = reg.begin_job();
    let b = reg.begin_job();
    let fa = reg
        .register(a, Path::new("a.html"), TempKind::File)
        .unwrap();
    let fb = reg
        .register(b, Path::new("b.html"), TempKind::File)
        .unwrap();
    fs::write(&fa, "a").unwrap();
    fs::write(&fb, "b").unwrap();
    assert_eq!(reg.resources(a), vec![fa.clone()]);

    reg.finish(a).unwrap();
    assert!(!fa.exists());
    assert!(fb.exists());
    assert_eq!(reg.finish(a).unwrap().removed.len(), 0);

    // Sweep keeps resources of active jobs.
    reg.sweep(&[b]).unwrap();
    assert!(fb.exists());
    reg.sweep(&[]).unwrap();
    assert!(!fb.exists());
}

#[test]
fn only_managed_relative_paths_are_accepted() {
    let root = tempfile::tempdir().unwrap();
    let (reg, _) = TempRegistry::open(StdFs, root.path()).unwrap();
    let job = reg.begin_job();
    let other = reg.begin_job();
    for bad in ["", "../escape", "a/../../b", TEMP_MANIFEST_FILE] {
        assert!(
            reg.register(job, Path::new(bad), TempKind::File).is_err(),
            "{bad:?} accepted"
        );
    }
    let abs = root.path().join("abs.txt");
    assert!(reg.register(job, &abs, TempKind::File).is_err());
    reg.register(job, Path::new("x"), TempKind::File).unwrap();
    // Re-registering by the owner is fine; another job cannot claim it.
    reg.register(job, Path::new("x"), TempKind::File).unwrap();
    assert!(reg.register(other, Path::new("x"), TempKind::File).is_err());
}
