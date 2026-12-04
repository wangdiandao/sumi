//! Draft backups in the user-data drafts directory
//! (`docs/design/workspace.md#draft-backup-scheduling`,
//! `docs/design/product.md#installation-directories`).
//!
//! Every open document session that has unsaved content owns one draft file
//! named `date-filename.md` (UTF-8, the document's line endings) in
//! [`AppDirs::drafts`]. Each backup overwrites that file atomically: the
//! content goes to `.~<draft>.tmp` with `sync_all` and then replaces the
//! draft, so a crash leaves either the previous or the new complete backup.
//!
//! A manifest (`.sumi-drafts.json`, also replaced atomically) records each
//! draft's owner (launch and document), source path, encoding, BOM,
//! line-ending style, final-newline attribute, unsaved flag, scroll
//! position and revision. Cleanup only touches files named by the manifest
//! (the draft, its temporary copy and the manifest's own temporary copy) and
//! never deletes by guessed paths (`docs/design/rendering.md#cancellation-cleanup`).
//!
//! Drafts that were still active when the previous launch ended were left
//! behind by an abnormal exit and are offered by
//! [`DraftStore::recoverable`]; drafts kept by "Don't Save" stay in the
//! folder for "Recover Unsaved Drafts".

use crate::error::PersistError;
use crate::fs::{FileSystem, StdFs};
use crate::save::Session;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use sumi_config::AppDirs;
use sumi_document::DocumentId;

/// File name of the drafts manifest inside the drafts directory.
pub const DRAFT_MANIFEST_FILE: &str = ".sumi-drafts.json";
const MANIFEST_TEMP_FILE: &str = ".sumi-drafts.json.~tmp";
const MANIFEST_CORRUPT_FILE: &str = ".sumi-drafts.json.corrupt";
const MANIFEST_VERSION: u32 = 1;
const MAX_NAME_ATTEMPTS: u32 = 10_000;

/// Scroll position recorded with a backup (`ScrollAnchor` without the
/// session-local node ID).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftScroll {
    /// Logical text offset (Unicode scalar values) at the top of the viewport.
    pub text_offset: u64,
    /// Offset of that position from the viewport top, in pixels.
    pub viewport_offset: f64,
    /// Horizontal scroll offset, in pixels.
    pub horizontal_offset: f64,
}

/// Wall-clock time used to date draft file names, supplied by the
/// application (tests inject fixed values).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftClock {
    /// Milliseconds since the Unix epoch (UTC).
    pub unix_ms: i64,
    /// Local time-zone offset from UTC in minutes.
    pub utc_offset_minutes: i32,
}

impl DraftClock {
    /// Local calendar date `(year, month, day)`.
    #[must_use]
    pub fn local_date(&self) -> (i64, u32, u32) {
        let local = self
            .unix_ms
            .saturating_add(i64::from(self.utc_offset_minutes) * 60_000);
        civil_from_days(local.div_euclid(86_400_000))
    }

    /// `YYYY-MM-DD` of [`local_date`](Self::local_date).
    #[must_use]
    pub fn date_stamp(&self) -> String {
        let (y, m, d) = self.local_date();
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// Days since 1970-01-01 → proleptic Gregorian `(year, month, day)`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

/// What the application hands over with each backup besides the document.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftMeta {
    /// Wall-clock time (dates a new draft file name).
    pub clock: DraftClock,
    /// Current scroll position.
    pub scroll: DraftScroll,
    /// Localized display name of an untitled document (e.g. "Untitled"),
    /// used for its draft file name.
    pub untitled_name: String,
}

/// Lifecycle of a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DraftStatus {
    /// Owned by an open session. Still active in a later launch means the
    /// owning launch ended abnormally.
    Active,
    /// Kept on purpose ("Don't Save" on close, or already recovered); stays
    /// in the drafts folder for the user.
    Kept,
}

/// One draft as recorded in the manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftEntry {
    /// File name inside the drafts directory (`date-filename.md`).
    pub file: String,
    /// Launch that created the draft.
    pub launch: u64,
    /// Document ID within that launch.
    pub document: u64,
    /// Lifecycle status.
    pub status: DraftStatus,
    /// Document path, `None` for an untitled document.
    pub source_path: Option<PathBuf>,
    /// File encoding name (e.g. `"UTF-8"`, `"gb18030"`).
    pub encoding: String,
    /// Whether the file is written with a BOM.
    pub bom: bool,
    /// Dominant line ending (`"lf"`, `"crlf"`, `"cr"`).
    pub line_ending: String,
    /// "Insert final newline on save".
    pub final_newline: bool,
    /// Whether the document had unsaved content at the backup.
    pub dirty: bool,
    /// Scroll position at the backup.
    pub scroll: DraftScroll,
    /// Session epoch at the backup.
    pub epoch: u64,
    /// Revision at the backup.
    pub revision: u64,
    /// Wall-clock time of the last complete backup; `None` while only the
    /// name is reserved.
    pub written_at_ms: Option<i64>,
}

impl DraftEntry {
    fn owned_by(&self, launch: u64, document: DocumentId) -> bool {
        self.launch == launch && self.document == document.0
    }

    fn temp_file(&self) -> String {
        format!(".~{}.tmp", self.file)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    last_launch: u64,
    drafts: Vec<DraftEntry>,
}

/// Result of one backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftWrite {
    /// The draft file now holds the current content.
    Written(PathBuf),
    /// The draft already holds this revision.
    Unchanged,
    /// Clean document without a draft: nothing to protect.
    NotNeeded,
}

/// What [`DraftStore::open`] cleaned up at launch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftStartup {
    /// The manifest was unreadable; it was moved to
    /// `.sumi-drafts.json.corrupt` and a new one started. Draft files stay
    /// in the folder.
    pub manifest_reset: bool,
    /// Temporary copies of interrupted backups that were removed.
    pub removed_temps: Vec<PathBuf>,
    /// Manifest entries dropped because their draft file does not exist.
    pub dropped_entries: usize,
    /// Number of drafts from an abnormal exit (see [`DraftStore::recoverable`]).
    pub recoverable: usize,
}

/// The drafts directory and its manifest.
#[derive(Debug)]
pub struct DraftStore<F = StdFs> {
    fs: F,
    dir: PathBuf,
    launch: u64,
    manifest: Mutex<Manifest>,
}

impl DraftStore<StdFs> {
    /// The store in the user-data drafts directory.
    pub fn system(dirs: &AppDirs) -> Result<(Self, DraftStartup), PersistError> {
        Self::open(StdFs, dirs.drafts())
    }
}

impl<F: FileSystem> DraftStore<F> {
    /// Opens the store at launch: creates the directory, reads the manifest,
    /// removes temporary copies recorded by it, drops entries whose draft
    /// no longer exists and starts a new launch number.
    pub fn open(fs: F, dir: impl Into<PathBuf>) -> Result<(Self, DraftStartup), PersistError> {
        let dir = dir.into();
        fs.create_dir_all(&dir)
            .map_err(|e| PersistError::io(&dir, e, None))?;
        let mut startup = DraftStartup::default();
        let manifest_path = dir.join(DRAFT_MANIFEST_FILE);
        let mut manifest = match fs.read(&manifest_path) {
            Ok(bytes) => match serde_json::from_slice::<Manifest>(&bytes) {
                Ok(m) if m.version == MANIFEST_VERSION => m,
                _ => {
                    startup.manifest_reset = true;
                    let corrupt = dir.join(MANIFEST_CORRUPT_FILE);
                    fs.replace(&manifest_path, &corrupt)
                        .map_err(|e| PersistError::io(&manifest_path, e, None))?;
                    Manifest::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Manifest::default(),
            Err(e) => return Err(PersistError::io(&manifest_path, e, None)),
        };
        manifest.version = MANIFEST_VERSION;

        let mut temps = vec![dir.join(MANIFEST_TEMP_FILE)];
        temps.extend(manifest.drafts.iter().map(|e| dir.join(e.temp_file())));
        for temp in temps {
            match fs.remove(&temp) {
                Ok(()) => startup.removed_temps.push(temp),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(PersistError::io(&temp, e, None)),
            }
        }
        let before = manifest.drafts.len();
        manifest
            .drafts
            .retain_mut(|e| match fs.stat(&dir.join(&e.file)) {
                Ok(stat) if !stat.is_dir => {
                    // Interrupted between the draft replace and the manifest
                    // update: the draft itself is complete.
                    if e.written_at_ms.is_none() {
                        e.written_at_ms = Some(stat.modified.map_or(0, unix_ms));
                    }
                    true
                }
                _ => false,
            });
        startup.dropped_entries = before - manifest.drafts.len();

        manifest.last_launch += 1;
        let launch = manifest.last_launch;
        let store = Self {
            fs,
            dir,
            launch,
            manifest: Mutex::new(manifest),
        };
        {
            let manifest = store.lock();
            store.persist(&manifest)?;
        }
        startup.recoverable = store.recoverable().len();
        Ok((store, startup))
    }

    /// The drafts directory ("Recover Unsaved Drafts" opens it in the
    /// system file manager).
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file system.
    pub fn fs(&self) -> &F {
        &self.fs
    }

    /// Number of the current launch.
    #[must_use]
    pub fn launch(&self) -> u64 {
        self.launch
    }

    /// Absolute path of a draft file.
    #[must_use]
    pub fn path_of(&self, entry: &DraftEntry) -> PathBuf {
        self.dir.join(&entry.file)
    }

    /// All recorded drafts.
    #[must_use]
    pub fn entries(&self) -> Vec<DraftEntry> {
        self.lock().drafts.clone()
    }

    /// The draft of `document` in the current launch, if any.
    #[must_use]
    pub fn entry(&self, document: DocumentId) -> Option<DraftEntry> {
        self.lock()
            .drafts
            .iter()
            .find(|e| e.owned_by(self.launch, document))
            .cloned()
    }

    /// Drafts with unsaved content left active by an earlier launch, i.e.
    /// by an abnormal exit (F11), newest first.
    #[must_use]
    pub fn recoverable(&self) -> Vec<DraftEntry> {
        let mut list: Vec<DraftEntry> = self
            .lock()
            .drafts
            .iter()
            .filter(|e| {
                e.launch < self.launch
                    && e.status == DraftStatus::Active
                    && e.dirty
                    && e.written_at_ms.is_some()
            })
            .cloned()
            .collect();
        list.sort_by_key(|e| std::cmp::Reverse(e.written_at_ms));
        list
    }

    /// Backs up the session's committed text (an uncommitted IME
    /// composition is not part of it).
    ///
    /// A clean document without a draft needs no backup; a draft that
    /// already holds this epoch, revision, unsaved flag and path is left
    /// alone. On failure the previous backup stays intact.
    pub fn backup(&self, session: &Session, meta: &DraftMeta) -> Result<DraftWrite, PersistError> {
        let doc = session.document();
        let mut manifest = self.lock();
        let index = manifest
            .drafts
            .iter()
            .position(|e| e.owned_by(self.launch, doc.id()));
        let index = match index {
            None if !doc.is_dirty() => return Ok(DraftWrite::NotNeeded),
            None => {
                let file = self.unique_name(&manifest, session, meta)?;
                manifest
                    .drafts
                    .push(self.describe(file, session, meta, None));
                if let Err(e) = self.persist(&manifest) {
                    manifest.drafts.pop();
                    return Err(e);
                }
                manifest.drafts.len() - 1
            }
            Some(i) => {
                let e = &manifest.drafts[i];
                if e.written_at_ms.is_some()
                    && e.epoch == doc.epoch()
                    && e.revision == doc.revision()
                    && e.dirty == doc.is_dirty()
                    && e.source_path.as_ref() == doc.path()
                {
                    return Ok(DraftWrite::Unchanged);
                }
                i
            }
        };
        let entry = &manifest.drafts[index];
        let target = self.dir.join(&entry.file);
        let temp = self.dir.join(entry.temp_file());
        let bytes = doc
            .format()
            .line_endings
            .denormalize(doc.text())
            .into_bytes();
        self.write_atomic(&temp, &target, &bytes)?;
        let file = entry.file.clone();
        manifest.drafts[index] = self.describe(file, session, meta, Some(meta.clock.unix_ms));
        self.persist(&manifest)?;
        Ok(DraftWrite::Written(target))
    }

    /// "Don't Save" on close: the draft stays in the folder (F18). Returns
    /// its path. Back up the final content with [`backup`](Self::backup)
    /// first.
    pub fn keep(&self, document: DocumentId) -> Result<Option<PathBuf>, PersistError> {
        let mut manifest = self.lock();
        let Some(entry) = manifest
            .drafts
            .iter_mut()
            .find(|e| e.owned_by(self.launch, document))
        else {
            return Ok(None);
        };
        entry.status = DraftStatus::Kept;
        let path = self.dir.join(&entry.file);
        self.persist(&manifest)?;
        Ok(Some(path))
    }

    /// The document closed with nothing unsaved: removes its draft and the
    /// manifest entry (idempotent).
    pub fn discard(&self, document: DocumentId) -> Result<(), PersistError> {
        let mut manifest = self.lock();
        let Some(index) = manifest
            .drafts
            .iter()
            .position(|e| e.owned_by(self.launch, document))
        else {
            return Ok(());
        };
        let entry = manifest.drafts[index].clone();
        for path in [self.dir.join(entry.temp_file()), self.dir.join(&entry.file)] {
            match self.fs.remove(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(PersistError::io(&path, e, None)),
            }
        }
        manifest.drafts.remove(index);
        self.persist(&manifest)
    }

    /// Reads a draft's text (LF-normalized).
    pub fn read(&self, entry: &DraftEntry) -> Result<String, PersistError> {
        let path = self.path_of(entry);
        let bytes = self
            .fs
            .read(&path)
            .map_err(|e| PersistError::io(&path, e, None))?;
        let ending =
            sumi_text::LineEnding::from_id(&entry.line_ending).unwrap_or(sumi_text::LineEnding::Lf);
        Ok(sumi_text::load_text(&bytes, Some(sumi_text::TextEncoding::UTF8), ending).text)
    }

    /// Marks a draft as handled (recovered or dismissed by the user): it
    /// stays in the folder but is no longer offered by
    /// [`recoverable`](Self::recoverable).
    pub fn set_kept(&self, entry: &DraftEntry) -> Result<(), PersistError> {
        let mut manifest = self.lock();
        if let Some(e) = manifest
            .drafts
            .iter_mut()
            .find(|e| e.launch == entry.launch && e.document == entry.document)
        {
            e.status = DraftStatus::Kept;
            self.persist(&manifest)?;
        }
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Manifest> {
        self.manifest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn describe(
        &self,
        file: String,
        session: &Session,
        meta: &DraftMeta,
        written_at_ms: Option<i64>,
    ) -> DraftEntry {
        let doc = session.document();
        let format = doc.format();
        DraftEntry {
            file,
            launch: self.launch,
            document: doc.id().0,
            status: DraftStatus::Active,
            source_path: doc.path().cloned(),
            encoding: format.encoding.name().to_owned(),
            bom: format.bom,
            line_ending: format.line_endings.dominant().id().to_owned(),
            final_newline: doc.insert_final_newline(),
            dirty: doc.is_dirty(),
            scroll: meta.scroll,
            epoch: doc.epoch(),
            revision: doc.revision(),
            written_at_ms,
        }
    }

    /// `date-filename.md`, with ` (n)` appended when the name is taken by
    /// another draft or an existing file.
    fn unique_name(
        &self,
        manifest: &Manifest,
        session: &Session,
        meta: &DraftMeta,
    ) -> Result<String, PersistError> {
        let stem = session
            .document()
            .path()
            .and_then(|p| p.file_stem())
            .map_or_else(
                || meta.untitled_name.clone(),
                |s| s.to_string_lossy().into_owned(),
            );
        let stem = sanitize(&stem);
        let date = meta.clock.date_stamp();
        for n in 1..=MAX_NAME_ATTEMPTS {
            let name = if n == 1 {
                format!("{date}-{stem}.md")
            } else {
                format!("{date}-{stem} ({n}).md")
            };
            let lower = name.to_lowercase();
            if manifest
                .drafts
                .iter()
                .any(|e| e.file.to_lowercase() == lower)
            {
                continue;
            }
            match self.fs.stat(&self.dir.join(&name)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(name),
                _ => continue,
            }
        }
        Err(PersistError::io(
            &self.dir,
            io::Error::new(io::ErrorKind::AlreadyExists, "no free draft name"),
            None,
        ))
    }

    /// Temporary copy with `sync_all`, then atomic replace. The temporary
    /// copy is removed on failure.
    fn write_atomic(&self, temp: &Path, target: &Path, bytes: &[u8]) -> Result<(), PersistError> {
        if let Err(e) = self.fs.write_file(temp, bytes) {
            let _ = self.fs.remove(temp);
            return Err(PersistError::io(target, e, None));
        }
        if let Err(e) = self.fs.replace(temp, target) {
            let _ = self.fs.remove(temp);
            return Err(PersistError::io(target, e, None));
        }
        Ok(())
    }

    fn persist(&self, manifest: &Manifest) -> Result<(), PersistError> {
        let path = self.dir.join(DRAFT_MANIFEST_FILE);
        let bytes = serde_json::to_vec_pretty(manifest)
            .map_err(|e| PersistError::io(&path, io::Error::other(e), None))?;
        self.write_atomic(&self.dir.join(MANIFEST_TEMP_FILE), &path, &bytes)
    }
}

fn unix_ms(time: std::time::SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Makes a display name safe as a file name on every platform.
fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('.');
    if trimmed.is_empty() {
        "Untitled".to_owned()
    } else {
        trimmed.chars().take(120).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_791), (2026, 12, 4));
    }

    #[test]
    fn date_stamp_uses_local_offset() {
        // 2026-12-04T20:30:00Z
        let utc = DraftClock {
            unix_ms: 1_796_416_200_000,
            utc_offset_minutes: 0,
        };
        assert_eq!(utc.date_stamp(), "2026-12-04");
        let east = DraftClock {
            utc_offset_minutes: 8 * 60,
            ..utc
        };
        assert_eq!(east.date_stamp(), "2026-12-05");
        let west = DraftClock {
            unix_ms: 1_796_342_400_000, // 2026-12-04T00:00:00Z
            utc_offset_minutes: -60,
        };
        assert_eq!(west.date_stamp(), "2026-12-03");
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize("a/b:c?"), "a_b_c_");
        assert_eq!(sanitize("  "), "Untitled");
        assert_eq!(sanitize("..hidden."), "hidden");
        assert_eq!(sanitize("笔记"), "笔记");
    }
}
