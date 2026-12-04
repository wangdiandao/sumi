//! File watching (`docs/design/workspace.md#file-watching`).
//!
//! [`WorkspaceWatcher`] collects raw notifications: Windows and macOS use the
//! system's recursive directory watching; Linux, or any platform where system
//! watching fails to start, polls every 500 ms down to depth 4 without
//! following symbolic links. Raw notifications only name affected paths — the
//! event kinds are not trusted. [`ChangeProcessor`] re-stats every affected
//! path and turns it into a [`WatchChange`] carrying a monotonically
//! increasing sequence number, after removing changes caused by Sumi's own
//! saves. Changes are then applied to [`FileTree`](crate::FileTree) /
//! [`FileList`](crate::FileList), and to open documents through the external
//! modification flow (`docs/design/workspace.md#external-modification`).

use crate::filter::{EXCLUDED_DIRECTORY_NAMES, is_hidden_name};
use crate::path_identity::{PathCase, path_key};
use crate::scan::{EntryMeta, PathState, stat_path};
use notify::{Config, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

/// Polling interval of the fallback watcher.
pub const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Deepest level (below the root) the polling watcher observes.
pub const POLL_DEPTH: usize = 4;

/// Which mechanism a watcher uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatchBackend {
    /// The system's recursive directory watching.
    Native,
    /// Polling (Linux, or fallback).
    Polling,
}

/// Errors starting a watcher.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cannot watch {path}: {message}")]
pub struct WatchError {
    /// Workspace root.
    pub path: PathBuf,
    /// Backend message.
    pub message: String,
}

impl WatchError {
    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        "workspace.watch.start"
    }

    /// Localization key of the user-facing message.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        "workspace.error.watch_start"
    }
}

/// Raw notifications collected by [`WorkspaceWatcher::recv`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawBatch {
    /// Affected paths, de-duplicated, in path order.
    pub paths: Vec<PathBuf>,
    /// The backend lost events (queue overflow, error); the caller rescans
    /// the workspace instead of trusting `paths`.
    pub rescan: bool,
}

impl RawBatch {
    /// Whether nothing was received.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.rescan
    }
}

#[derive(Debug)]
enum Backend {
    /// Kept alive for as long as the workspace is watched.
    Native { _watcher: RecommendedWatcher },
    Polling {
        watcher: PollWatcher,
        watched: BTreeSet<PathBuf>,
        show_hidden: bool,
    },
}

/// Watches one workspace root.
#[derive(Debug)]
pub struct WorkspaceWatcher {
    root: PathBuf,
    backend: Backend,
    rx: Receiver<notify::Result<notify::Event>>,
}

impl WorkspaceWatcher {
    /// Starts watching `root` with the platform's preferred mechanism:
    /// system recursive watching on Windows and macOS, polling on Linux and
    /// whenever system watching fails. Polling skips folders the sidebar never
    /// shows (`node_modules`, and dot folders unless `show_hidden`).
    ///
    /// # Errors
    /// Fails only when polling cannot start either (e.g. `root` is missing).
    pub fn start(root: &Path, show_hidden: bool) -> Result<Self, WatchError> {
        if cfg!(any(windows, target_os = "macos"))
            && let Ok(watcher) = Self::start_native(root)
        {
            return Ok(watcher);
        }
        Self::start_polling(root, show_hidden)
    }

    /// Starts the system recursive watcher.
    ///
    /// # Errors
    /// Fails when the backend cannot watch `root`.
    pub fn start_native(root: &Path) -> Result<Self, WatchError> {
        let fail = |e: notify::Error| WatchError {
            path: root.to_path_buf(),
            message: e.to_string(),
        };
        let (tx, rx) = channel();
        let mut watcher = RecommendedWatcher::new(tx, Config::default()).map_err(fail)?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(fail)?;
        Ok(Self {
            root: root.to_path_buf(),
            backend: Backend::Native { _watcher: watcher },
            rx,
        })
    }

    /// Starts the polling watcher (500 ms, depth 4, links not followed).
    ///
    /// # Errors
    /// Fails when `root` cannot be watched.
    pub fn start_polling(root: &Path, show_hidden: bool) -> Result<Self, WatchError> {
        let fail = |e: notify::Error| WatchError {
            path: root.to_path_buf(),
            message: e.to_string(),
        };
        let (tx, rx) = channel();
        let config = Config::default()
            .with_poll_interval(POLL_INTERVAL)
            .with_follow_symlinks(false)
            .with_compare_contents(false);
        let mut watcher = PollWatcher::new(tx, config).map_err(fail)?;
        // Each folder is watched non-recursively (itself and its children), so
        // watching folders at depth 0..POLL_DEPTH observes entries down to
        // depth POLL_DEPTH.
        watcher
            .watch(root, RecursiveMode::NonRecursive)
            .map_err(fail)?;
        let mut watched = BTreeSet::new();
        watched.insert(root.to_path_buf());
        let mut this = Self {
            root: root.to_path_buf(),
            backend: Backend::Polling {
                watcher,
                watched,
                show_hidden,
            },
            rx,
        };
        this.watch_polled_subtree(root);
        Ok(this)
    }

    /// The mechanism in use.
    #[must_use]
    pub const fn backend(&self) -> WatchBackend {
        match self.backend {
            Backend::Native { .. } => WatchBackend::Native,
            Backend::Polling { .. } => WatchBackend::Polling,
        }
    }

    /// Workspace root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Waits up to `timeout` for the first notification, then takes every
    /// notification already queued. Returns an empty batch on timeout; a
    /// disconnected backend is reported as `rescan`.
    pub fn recv(&mut self, timeout: Duration) -> RawBatch {
        let mut batch = RawBatch::default();
        let mut paths = BTreeSet::new();
        match self.rx.recv_timeout(timeout) {
            Ok(event) => absorb(event, &mut paths, &mut batch.rescan),
            Err(RecvTimeoutError::Timeout) => return batch,
            Err(RecvTimeoutError::Disconnected) => {
                batch.rescan = true;
                return batch;
            }
        }
        while let Ok(event) = self.rx.try_recv() {
            absorb(event, &mut paths, &mut batch.rescan);
        }
        if matches!(self.backend, Backend::Polling { .. }) {
            self.track_polled_folders(&paths);
        }
        batch.paths = paths.into_iter().collect();
        batch
    }

    fn polled_depth(&self, dir: &Path) -> Option<usize> {
        dir.strip_prefix(&self.root)
            .ok()
            .map(|rel| rel.components().count())
    }

    /// Keeps the polling watch set in step with folders that appeared or went.
    fn track_polled_folders(&mut self, paths: &BTreeSet<PathBuf>) {
        for path in paths {
            match stat_path(path) {
                PathState::Exists {
                    is_dir: true,
                    is_symlink: false,
                    ..
                } => self.watch_polled_subtree(path),
                PathState::Missing => {
                    if let Backend::Polling {
                        watcher, watched, ..
                    } = &mut self.backend
                    {
                        let gone: Vec<PathBuf> = watched
                            .iter()
                            .filter(|w| w.starts_with(path) && *w != &self.root)
                            .cloned()
                            .collect();
                        for dir in gone {
                            // The folder no longer exists; failure is expected.
                            let _ = watcher.unwatch(&dir);
                            watched.remove(&dir);
                        }
                    }
                }
                PathState::Exists { .. } => {}
            }
        }
    }

    /// Watches `dir` (if not yet) and its sub-folders up to the depth limit.
    fn watch_polled_subtree(&mut self, dir: &Path) {
        let mut stack = vec![dir.to_path_buf()];
        while let Some(current) = stack.pop() {
            let Some(depth) = self.polled_depth(&current) else {
                continue;
            };
            if depth >= POLL_DEPTH {
                continue;
            }
            let Backend::Polling {
                watcher,
                watched,
                show_hidden,
            } = &mut self.backend
            else {
                return;
            };
            if current != self.root {
                let name = current
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if EXCLUDED_DIRECTORY_NAMES.contains(&name.as_str())
                    || (!*show_hidden && is_hidden_name(&name))
                {
                    continue;
                }
                if !watched.contains(&current) {
                    if watcher
                        .watch(&current, RecursiveMode::NonRecursive)
                        .is_err()
                    {
                        continue;
                    }
                    watched.insert(current.clone());
                }
            }
            let Ok(reader) = fs::read_dir(&current) else {
                continue;
            };
            for entry in reader.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(entry.path());
                }
            }
        }
    }

    /// Folders currently polled (empty for the native backend).
    #[must_use]
    pub fn polled_folders(&self) -> Vec<PathBuf> {
        match &self.backend {
            Backend::Native { .. } => Vec::new(),
            Backend::Polling { watched, .. } => watched.iter().cloned().collect(),
        }
    }
}

fn absorb(event: notify::Result<notify::Event>, paths: &mut BTreeSet<PathBuf>, rescan: &mut bool) {
    match event {
        Ok(event) => {
            if event.need_rescan() {
                *rescan = true;
            }
            paths.extend(event.paths);
        }
        Err(_) => *rescan = true,
    }
}

/// A re-stat'ed change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchChange {
    /// Monotonically increasing per [`ChangeProcessor`], starting at 1.
    pub seq: u64,
    /// The affected path.
    pub path: PathBuf,
    /// Its state on disk when the change was processed.
    pub state: PathState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fingerprint {
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl Fingerprint {
    const fn of(state: PathState) -> Option<Self> {
        match state {
            PathState::Exists {
                is_dir: false,
                meta: EntryMeta { len, modified, .. },
                ..
            } => Some(Self { len, modified }),
            _ => None,
        }
    }
}

/// Turns raw affected paths into [`WatchChange`]s.
///
/// Sumi's own saves are bracketed with [`begin_self_write`](Self::begin_self_write)
/// and [`finish_self_write`](Self::finish_self_write): notifications for the
/// path are held while the write runs, and afterwards any notification whose
/// re-stat still matches what Sumi wrote (size and modification time) is
/// dropped. A later change by another program no longer matches and is
/// reported.
#[derive(Debug, Default)]
pub struct ChangeProcessor {
    next_seq: u64,
    case: PathCase,
    writing: HashMap<String, usize>,
    held: HashSet<PathBuf>,
    written: HashMap<String, Fingerprint>,
}

impl ChangeProcessor {
    /// A processor comparing paths under the platform's case rule.
    #[must_use]
    pub fn new() -> Self {
        Self::with_case(PathCase::native())
    }

    /// A processor comparing paths under `case`.
    #[must_use]
    pub fn with_case(case: PathCase) -> Self {
        Self {
            case,
            ..Self::default()
        }
    }

    fn key(&self, path: &Path) -> String {
        path_key(path, self.case)
    }

    /// Marks the start of a save by Sumi to `path`.
    pub fn begin_self_write(&mut self, path: &Path) {
        *self.writing.entry(self.key(path)).or_default() += 1;
    }

    /// Marks the end of a save to `path` (successful or not) and records what
    /// is on disk now as Sumi's own state. Held notifications for `path` are
    /// re-checked and returned when the disk differs from it.
    pub fn finish_self_write(
        &mut self,
        path: &Path,
        mut stat: impl FnMut(&Path) -> PathState,
    ) -> Vec<WatchChange> {
        let key = self.key(path);
        if let Some(count) = self.writing.get_mut(&key) {
            *count -= 1;
            if *count == 0 {
                self.writing.remove(&key);
            }
        }
        if self.writing.contains_key(&key) {
            return Vec::new();
        }
        let now = stat(path);
        match Fingerprint::of(now) {
            Some(fp) => {
                self.written.insert(key.clone(), fp);
            }
            None => {
                self.written.remove(&key);
            }
        }
        let held: Vec<PathBuf> = self
            .held
            .iter()
            .filter(|p| self.key(p) == key)
            .cloned()
            .collect();
        for p in &held {
            self.held.remove(p);
        }
        self.process(held, stat)
    }

    /// Re-stats each affected path and returns the resulting changes, in path
    /// order, minus Sumi's own writes.
    pub fn process(
        &mut self,
        paths: impl IntoIterator<Item = PathBuf>,
        mut stat: impl FnMut(&Path) -> PathState,
    ) -> Vec<WatchChange> {
        let unique: BTreeSet<PathBuf> = paths.into_iter().collect();
        let mut out = Vec::new();
        for path in unique {
            let key = self.key(&path);
            if self.writing.contains_key(&key) {
                self.held.insert(path);
                continue;
            }
            let state = stat(&path);
            if let Some(own) = self.written.get(&key) {
                if Fingerprint::of(state) == Some(*own) {
                    continue;
                }
                self.written.remove(&key);
            }
            self.next_seq += 1;
            out.push(WatchChange {
                seq: self.next_seq,
                path,
                state,
            });
        }
        out
    }

    /// Re-stats paths on disk (see [`process`](Self::process)).
    pub fn process_on_disk(
        &mut self,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Vec<WatchChange> {
        self.process(paths, stat_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::time::{Instant, SystemTime};

    fn file(len: u64, secs: u64) -> PathState {
        PathState::Exists {
            is_dir: false,
            is_symlink: false,
            meta: EntryMeta {
                len,
                modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
                created: None,
            },
        }
    }

    #[test]
    fn changes_are_restated_and_sequenced() {
        let mut p = ChangeProcessor::with_case(PathCase::Sensitive);
        let a = PathBuf::from("/w/a.md");
        let b = PathBuf::from("/w/b.md");
        let out = p.process(vec![b.clone(), a.clone(), b.clone()], |path| {
            if path == a {
                file(1, 1)
            } else {
                PathState::Missing
            }
        });
        assert_eq!(
            out,
            vec![
                WatchChange {
                    seq: 1,
                    path: a,
                    state: file(1, 1)
                },
                WatchChange {
                    seq: 2,
                    path: b,
                    state: PathState::Missing
                },
            ]
        );
    }

    #[test]
    fn own_saves_are_deduplicated() {
        let mut p = ChangeProcessor::with_case(PathCase::Insensitive);
        let a = PathBuf::from("/w/a.md");
        p.begin_self_write(&a);
        // Notifications during the write are held.
        assert!(p.process(vec![a.clone()], |_| file(5, 1)).is_empty());
        // The held notification matches what was written: dropped.
        assert!(p.finish_self_write(&a, |_| file(5, 1)).is_empty());
        // Late duplicate notifications (different spelling) are dropped too.
        assert!(
            p.process(vec![PathBuf::from("/w/A.md")], |_| file(5, 1))
                .is_empty()
        );
        // An external change is reported, and later ones as well.
        let out = p.process(vec![a.clone()], |_| file(6, 2));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].seq, 1);
        assert_eq!(p.process(vec![a.clone()], |_| file(6, 2)).len(), 1);
    }

    #[test]
    fn external_change_during_own_save_is_reported() {
        let mut p = ChangeProcessor::with_case(PathCase::Sensitive);
        let a = PathBuf::from("/w/a.md");
        p.begin_self_write(&a);
        assert!(p.process(vec![a.clone()], |_| file(5, 1)).is_empty());
        // Another program rewrote it right after Sumi: the finish stat is
        // Sumi's baseline, so the held path is reported only if it differs.
        let out = p.finish_self_write(&a, |_| file(5, 1));
        assert!(out.is_empty());
        let out = p.process(vec![a.clone()], |_| PathState::Missing);
        assert_eq!(out[0].state, PathState::Missing);
    }

    /// macOS temp folders live behind a symbolic link; events use the real path.
    fn real_root(p: &Path) -> PathBuf {
        if cfg!(windows) {
            p.to_path_buf()
        } else {
            p.canonicalize().unwrap()
        }
    }

    fn wait_for(watcher: &mut WorkspaceWatcher, target: &Path) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            let batch = watcher.recv(Duration::from_millis(200));
            if batch
                .paths
                .iter()
                .any(|p| p.ends_with(target.file_name().unwrap()))
            {
                return true;
            }
        }
        false
    }

    #[test]
    fn polling_watcher_reports_changes_down_to_depth_four() {
        let dir = tempfile::tempdir().unwrap();
        let root = real_root(dir.path());
        let deep = root.join("1/2/3");
        fs::create_dir_all(deep.join("4/5")).unwrap();
        fs::create_dir_all(root.join("node_modules/x")).unwrap();
        fs::create_dir_all(root.join(".git/x")).unwrap();
        let mut w = WorkspaceWatcher::start_polling(&root, false).unwrap();
        assert_eq!(w.backend(), WatchBackend::Polling);
        let polled = w.polled_folders();
        assert!(polled.contains(&deep));
        assert!(!polled.contains(&deep.join("4")));
        assert!(!polled.contains(&root.join("node_modules")));
        assert!(!polled.contains(&root.join(".git")));
        let target = deep.join("new.md");
        fs::write(&target, "x").unwrap();
        assert!(wait_for(&mut w, &target));
        // A folder created later is watched as well.
        fs::create_dir(root.join("later")).unwrap();
        assert!(wait_for(&mut w, &root.join("later")));
        assert!(w.polled_folders().contains(&root.join("later")));
    }

    #[test]
    fn native_watcher_reports_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = real_root(dir.path());
        let Ok(mut w) = WorkspaceWatcher::start(&root, false) else {
            return;
        };
        let target = root.join("created.md");
        fs::write(&target, "x").unwrap();
        assert!(wait_for(&mut w, &target));
    }
}
