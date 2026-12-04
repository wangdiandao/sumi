//! Shared helpers for the persistence integration tests: a fault-injecting
//! file system and document editing shortcuts.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use sumi_document::{DocumentId, EditRequest, EditSettings, Origin, Selection, TextEdit};
use sumi_persist::{
    DraftClock, DraftMeta, DraftScroll, FileStat, FileSystem, LoadOptions, Persistence, Session,
    StdFs,
};
use sumi_text::LineEnding;

/// 2026-12-04T20:30:00Z.
pub const NOW_MS: i64 = 1_796_416_200_000;

pub fn meta() -> DraftMeta {
    DraftMeta {
        clock: DraftClock {
            unix_ms: NOW_MS,
            utc_offset_minutes: 0,
        },
        scroll: DraftScroll {
            text_offset: 3,
            viewport_offset: 12.5,
            horizontal_offset: 0.0,
        },
        untitled_name: "Untitled".into(),
    }
}

pub fn opts() -> LoadOptions {
    LoadOptions {
        encoding: None,
        fallback_line_ending: LineEnding::Lf,
    }
}

pub fn open<F: FileSystem>(p: &Persistence<F>, id: u64, path: &Path) -> Session {
    p.open(DocumentId(id), path, &opts(), EditSettings::default())
        .unwrap()
        .0
}

/// Appends `text` as one typing transaction.
pub fn append(session: &mut Session, text: &str) {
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

/// Files in `dir` whose name starts with `.~` (temporary copies).
pub fn temp_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(".~"))
        .collect()
}

type Hook = Box<dyn Fn() + Send + Sync>;

/// Faults to inject; a name filter matches when the file name contains it.
#[derive(Default)]
pub struct Faults {
    /// `write_file` fails without writing.
    pub fail_write_file: Option<(String, io::ErrorKind)>,
    /// `write_file` writes half of the bytes, then fails with `StorageFull`.
    pub partial_write_file: Option<String>,
    /// `write_temp` fails without writing.
    pub fail_write_temp: Option<io::ErrorKind>,
    /// `replace` onto a matching target fails.
    pub fail_replace: Option<(String, io::ErrorKind)>,
    /// Number of further mutating operations before the "process" dies:
    /// every later mutating operation fails and does nothing.
    pub crash_after: Option<usize>,
    /// Runs inside `write_temp` after the temporary copy is complete
    /// (another program writing the target meanwhile).
    pub during_write_temp: Option<Hook>,
}

/// `StdFs` with injected faults.
#[derive(Default)]
pub struct FaultFs {
    pub faults: Mutex<Faults>,
    mutations: AtomicUsize,
}

impl std::fmt::Debug for FaultFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FaultFs")
    }
}

impl FaultFs {
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set(&self, change: impl FnOnce(&mut Faults)) {
        self.mutations.store(0, Ordering::SeqCst);
        change(&mut self.faults.lock().unwrap());
    }

    pub fn clear(&self) {
        *self.faults.lock().unwrap() = Faults::default();
    }

    fn mutate(&self) -> io::Result<()> {
        let n = self.mutations.fetch_add(1, Ordering::SeqCst);
        match self.faults.lock().unwrap().crash_after {
            Some(limit) if n >= limit => Err(io::Error::other("process crashed")),
            _ => Ok(()),
        }
    }
}

fn matches(path: &Path, filter: &str) -> bool {
    path.file_name()
        .is_some_and(|n| n.to_string_lossy().contains(filter))
}

impl FileSystem for FaultFs {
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
        self.mutate()?;
        if let Some(kind) = self.faults.lock().unwrap().fail_write_temp {
            return Err(io::Error::from(kind));
        }
        let temp = StdFs.write_temp(dir, prefix, bytes, permissions)?;
        if let Some(hook) = &self.faults.lock().unwrap().during_write_temp {
            hook();
        }
        Ok(temp)
    }
    fn replace(&self, temp: &Path, target: &Path) -> io::Result<()> {
        self.mutate()?;
        if let Some((filter, kind)) = &self.faults.lock().unwrap().fail_replace
            && matches(target, filter)
        {
            return Err(io::Error::from(*kind));
        }
        StdFs.replace(temp, target)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        self.mutate()?;
        StdFs.remove(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.mutate()?;
        StdFs.create_dir_all(path)
    }
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.mutate()?;
        let faults = self.faults.lock().unwrap();
        if let Some((filter, kind)) = &faults.fail_write_file
            && matches(path, filter)
        {
            return Err(io::Error::from(*kind));
        }
        if let Some(filter) = &faults.partial_write_file
            && matches(path, filter)
        {
            fs::write(path, &bytes[..bytes.len() / 2])?;
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        drop(faults);
        StdFs.write_file(path, bytes)
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.mutate()?;
        StdFs.remove_dir(path)
    }
}
