//! Manifest-based cleanup of application-managed temporary resources
//! (`docs/design/rendering.md#cancellation-cleanup`).
//!
//! Tasks that need temporary files or directories under
//! [`AppDirs::temp`](sumi_config::AppDirs::temp) (`.textpack` extraction,
//! export staging, …) register each path **before** creating it. The
//! manifest (`.sumi-temp.json`, replaced atomically) therefore names every
//! resource a crash can leave behind. Cleanup only removes paths that are
//! recorded in the manifest, lie inside the managed root and do not belong
//! to a current job; files are removed one by one and directories only when
//! empty — nothing is deleted recursively or by guessed paths.

use crate::error::PersistError;
use crate::fs::{FileSystem, StdFs};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use sumi_config::AppDirs;

/// File name of the temporary-resource manifest inside the managed root.
pub const TEMP_MANIFEST_FILE: &str = ".sumi-temp.json";
const TEMP_MANIFEST_TEMP: &str = ".sumi-temp.json.~tmp";
const TEMP_MANIFEST_CORRUPT: &str = ".sumi-temp.json.corrupt";
const TEMP_MANIFEST_VERSION: u32 = 1;

/// Owner of temporary resources (one export, one extraction, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TempJob {
    /// Launch that started the job.
    pub launch: u64,
    /// Job number within the launch.
    pub id: u64,
}

/// Kind of a registered resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TempKind {
    /// A file.
    File,
    /// A directory (removed only when empty).
    Dir,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TempEntry {
    path: PathBuf,
    kind: TempKind,
    job: TempJob,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TempManifest {
    version: u32,
    last_launch: u64,
    entries: Vec<TempEntry>,
}

#[derive(Debug, Default)]
struct State {
    manifest: TempManifest,
    next_job: u64,
}

/// What a cleanup removed and what it had to leave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TempCleanup {
    /// Removed (or already missing) resources.
    pub removed: Vec<PathBuf>,
    /// Resources that could not be removed (still recorded; retried by the
    /// next cleanup).
    pub kept: Vec<PathBuf>,
    /// The manifest was unreadable and was moved aside to
    /// `.sumi-temp.json.corrupt`; nothing it named was touched.
    pub manifest_reset: bool,
}

/// Registry of temporary resources in one application-managed directory.
#[derive(Debug)]
pub struct TempRegistry<F = StdFs> {
    fs: F,
    root: PathBuf,
    launch: u64,
    state: Mutex<State>,
}

impl TempRegistry<StdFs> {
    /// The registry for [`AppDirs::temp`].
    pub fn system(dirs: &AppDirs) -> Result<(Self, TempCleanup), PersistError> {
        Self::open(StdFs, dirs.temp())
    }
}

impl<F: FileSystem> TempRegistry<F> {
    /// Opens the registry at launch and removes everything recorded by
    /// earlier launches (resources left behind by a crash).
    pub fn open(fs: F, root: impl Into<PathBuf>) -> Result<(Self, TempCleanup), PersistError> {
        let root = root.into();
        fs.create_dir_all(&root)
            .map_err(|e| PersistError::io(&root, e, None))?;
        let mut cleanup = TempCleanup::default();
        let path = root.join(TEMP_MANIFEST_FILE);
        let mut manifest = match fs.read(&path) {
            Ok(bytes) => match serde_json::from_slice::<TempManifest>(&bytes) {
                Ok(m) if m.version == TEMP_MANIFEST_VERSION => m,
                _ => {
                    cleanup.manifest_reset = true;
                    fs.replace(&path, &root.join(TEMP_MANIFEST_CORRUPT))
                        .map_err(|e| PersistError::io(&path, e, None))?;
                    TempManifest::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => TempManifest::default(),
            Err(e) => return Err(PersistError::io(&path, e, None)),
        };
        manifest.version = TEMP_MANIFEST_VERSION;
        manifest.last_launch += 1;
        let launch = manifest.last_launch;
        let registry = Self {
            fs,
            root,
            launch,
            state: Mutex::new(State {
                manifest,
                next_job: 1,
            }),
        };
        let mut swept = registry.sweep(&[])?;
        swept.manifest_reset = cleanup.manifest_reset;
        Ok((registry, swept))
    }

    /// The managed root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Starts a job that will own temporary resources.
    pub fn begin_job(&self) -> TempJob {
        let mut state = self.lock();
        let id = state.next_job;
        state.next_job += 1;
        TempJob {
            launch: self.launch,
            id,
        }
    }

    /// Records `relative` (inside the managed root) for `job` and returns
    /// its absolute path. Call before creating the resource. Rejects
    /// absolute paths, `..`, the manifest itself and paths owned by another
    /// job.
    pub fn register(
        &self,
        job: TempJob,
        relative: &Path,
        kind: TempKind,
    ) -> Result<PathBuf, PersistError> {
        let invalid = || {
            PersistError::io(
                relative,
                io::Error::new(io::ErrorKind::InvalidInput, "not a managed relative path"),
                None,
            )
        };
        let valid = relative.components().next().is_some()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        let first = relative.iter().next().map(|s| s.to_string_lossy());
        if !valid
            || first.as_deref().is_some_and(|f| {
                f == TEMP_MANIFEST_FILE || f == TEMP_MANIFEST_TEMP || f == TEMP_MANIFEST_CORRUPT
            })
        {
            return Err(invalid());
        }
        let mut state = self.lock();
        if let Some(existing) = state
            .manifest
            .entries
            .iter()
            .find(|e| e.path.as_path() == relative)
        {
            if existing.job == job && existing.kind == kind {
                return Ok(self.root.join(relative));
            }
            return Err(PersistError::io(
                relative,
                io::Error::from(io::ErrorKind::AlreadyExists),
                None,
            ));
        }
        state.manifest.entries.push(TempEntry {
            path: relative.to_path_buf(),
            kind,
            job,
        });
        if let Err(e) = self.persist(&state.manifest) {
            state.manifest.entries.pop();
            return Err(e);
        }
        Ok(self.root.join(relative))
    }

    /// The job reached a terminal state: removes all its resources
    /// (idempotent).
    pub fn finish(&self, job: TempJob) -> Result<TempCleanup, PersistError> {
        self.remove_where(|e| e.job == job)
    }

    /// Removes every recorded resource whose job is not in `active`.
    pub fn sweep(&self, active: &[TempJob]) -> Result<TempCleanup, PersistError> {
        self.remove_where(|e| !active.contains(&e.job))
    }

    /// Recorded resources (relative paths) of `job`.
    #[must_use]
    pub fn resources(&self, job: TempJob) -> Vec<PathBuf> {
        self.lock()
            .manifest
            .entries
            .iter()
            .filter(|e| e.job == job)
            .map(|e| self.root.join(&e.path))
            .collect()
    }

    fn remove_where(&self, pick: impl Fn(&TempEntry) -> bool) -> Result<TempCleanup, PersistError> {
        let mut state = self.lock();
        let mut targets: Vec<TempEntry> = state
            .manifest
            .entries
            .iter()
            .filter(|e| pick(e))
            .cloned()
            .collect();
        // Files first, then directories from the deepest up.
        targets.sort_by_key(|e| {
            (
                e.kind == TempKind::Dir,
                std::cmp::Reverse(e.path.components().count()),
            )
        });
        let mut cleanup = TempCleanup::default();
        for entry in targets {
            let path = self.root.join(&entry.path);
            let result = match entry.kind {
                TempKind::File => self.fs.remove(&path),
                TempKind::Dir => self.fs.remove_dir(&path),
            };
            match result {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => {
                    cleanup.kept.push(path);
                    continue;
                }
            }
            state.manifest.entries.retain(|e| e != &entry);
            cleanup.removed.push(path);
        }
        self.persist(&state.manifest)?;
        Ok(cleanup)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn persist(&self, manifest: &TempManifest) -> Result<(), PersistError> {
        let path = self.root.join(TEMP_MANIFEST_FILE);
        let temp = self.root.join(TEMP_MANIFEST_TEMP);
        let bytes = serde_json::to_vec_pretty(manifest)
            .map_err(|e| PersistError::io(&path, io::Error::other(e), None))?;
        if let Err(e) = self.fs.write_file(&temp, &bytes) {
            let _ = self.fs.remove(&temp);
            return Err(PersistError::io(&path, e, None));
        }
        self.fs.replace(&temp, &path).map_err(|e| {
            let _ = self.fs.remove(&temp);
            PersistError::io(&path, e, None)
        })
    }
}
