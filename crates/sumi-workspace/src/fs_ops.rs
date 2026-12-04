//! Create, rename, duplicate, move and delete
//! (`docs/design/workspace.md#create-rename-copy-move-delete`,
//! `docs/design/workspace.md#tree-drag-behavior`).
//!
//! [`FileOps`] is the single business entry for file-system operations from
//! the file tree, the File menu and drag and drop. It never overwrites an
//! existing entry. It remembers the last operation so "Undo Last File
//! Operation" can revert it; this history is separate from any document's
//! text history (acceptance F15). Deleting goes to the system trash by
//! default; "Delete Permanently" cannot be undone.

use crate::path_identity::{PathCase, normalize_path, path_key};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Naming rules of a target platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NamePlatform {
    /// Windows (NTFS / FAT rules).
    Windows,
    /// macOS (APFS; `:` is reserved by Finder).
    MacOs,
    /// Linux and other Unix systems.
    Linux,
}

impl NamePlatform {
    /// The platform Sumi runs on.
    #[must_use]
    pub const fn native() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Why a file or folder name is not legal. Shown inside the name input box.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// Empty or only whitespace.
    #[error("name is empty")]
    Empty,
    /// `.` or `..`.
    #[error("name cannot be . or ..")]
    DotName,
    /// A character the platform does not allow.
    #[error("name contains the character {0:?}")]
    InvalidCharacter(char),
    /// A reserved device name on Windows (`CON`, `NUL`, `COM1`…).
    #[error("name is reserved by the system")]
    Reserved,
    /// Windows does not allow a trailing dot or space.
    #[error("name cannot end with a dot or space")]
    TrailingDotOrSpace,
    /// Longer than the file system allows (255 units).
    #[error("name is too long")]
    TooLong,
}

impl NameError {
    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Empty => "workspace.name.empty",
            Self::DotName => "workspace.name.dot",
            Self::InvalidCharacter(_) => "workspace.name.invalidCharacter",
            Self::Reserved => "workspace.name.reserved",
            Self::TrailingDotOrSpace => "workspace.name.trailingDotOrSpace",
            Self::TooLong => "workspace.name.tooLong",
        }
    }

    /// Localization key of the message shown in the input box.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            Self::Empty => "workspace.error.name_empty",
            Self::DotName => "workspace.error.name_dot",
            Self::InvalidCharacter(_) => "workspace.error.name_invalid_character",
            Self::Reserved => "workspace.error.name_reserved",
            Self::TrailingDotOrSpace => "workspace.error.name_trailing_dot_or_space",
            Self::TooLong => "workspace.error.name_too_long",
        }
    }
}

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Validates a single name component for the running platform.
///
/// # Errors
/// Returns the first rule the name breaks.
pub fn validate_name(name: &str) -> Result<(), NameError> {
    validate_name_for(name, NamePlatform::native())
}

/// Validates a single name component for `platform`.
///
/// # Errors
/// Returns the first rule the name breaks.
pub fn validate_name_for(name: &str, platform: NamePlatform) -> Result<(), NameError> {
    if name.trim().is_empty() {
        return Err(NameError::Empty);
    }
    if name == "." || name == ".." {
        return Err(NameError::DotName);
    }
    let invalid: &[char] = match platform {
        NamePlatform::Windows => &['<', '>', ':', '"', '/', '\\', '|', '?', '*'],
        NamePlatform::MacOs => &['/', ':'],
        NamePlatform::Linux => &['/'],
    };
    if let Some(c) = name.chars().find(|c| {
        invalid.contains(c) || *c == '\0' || (platform == NamePlatform::Windows && c.is_control())
    }) {
        return Err(NameError::InvalidCharacter(c));
    }
    match platform {
        NamePlatform::Windows => {
            if name.ends_with('.') || name.ends_with(' ') {
                return Err(NameError::TrailingDotOrSpace);
            }
            let stem = name.split('.').next().unwrap_or(name).trim_end();
            if WINDOWS_RESERVED
                .iter()
                .any(|r| r.eq_ignore_ascii_case(stem))
            {
                return Err(NameError::Reserved);
            }
            if name.encode_utf16().count() > 255 {
                return Err(NameError::TooLong);
            }
        }
        NamePlatform::MacOs | NamePlatform::Linux => {
            if name.len() > 255 {
                return Err(NameError::TooLong);
            }
        }
    }
    Ok(())
}

/// Errors of file operations.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FileOpError {
    /// The requested name is not legal.
    #[error(transparent)]
    InvalidName(#[from] NameError),
    /// The target already exists; nothing is overwritten.
    #[error("{0} already exists")]
    AlreadyExists(PathBuf),
    /// The source does not exist.
    #[error("{0} does not exist")]
    NotFound(PathBuf),
    /// Moving a folder into itself or one of its sub-folders.
    #[error("cannot move {0} into itself")]
    IntoItself(PathBuf),
    /// Another I/O failure.
    #[error("file operation on {path} failed: {message}")]
    Io {
        /// Affected path.
        path: PathBuf,
        /// I/O error kind.
        kind: io::ErrorKind,
        /// Operating-system message.
        message: String,
    },
    /// The system trash refused the operation.
    #[error("trash operation on {path} failed: {message}")]
    Trash {
        /// Affected path.
        path: PathBuf,
        /// Backend message.
        message: String,
    },
    /// No operation to undo.
    #[error("nothing to undo")]
    NothingToUndo,
    /// The files changed since the operation; undoing would overwrite or lose
    /// data.
    #[error("cannot undo: {0} changed since the operation")]
    UndoConflict(PathBuf),
    /// The platform cannot restore items from the trash (macOS).
    #[error("restoring from the trash is not supported on this platform")]
    UndoUnavailable,
}

impl FileOpError {
    /// Stable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidName(e) => e.code(),
            Self::AlreadyExists(_) => "workspace.fileOp.alreadyExists",
            Self::NotFound(_) => "workspace.fileOp.notFound",
            Self::IntoItself(_) => "workspace.fileOp.intoItself",
            Self::Io { .. } => "workspace.fileOp.io",
            Self::Trash { .. } => "workspace.fileOp.trash",
            Self::NothingToUndo => "workspace.fileOp.nothingToUndo",
            Self::UndoConflict(_) => "workspace.fileOp.undoConflict",
            Self::UndoUnavailable => "workspace.fileOp.undoUnavailable",
        }
    }

    /// Localization key of the user-facing message.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            Self::InvalidName(e) => e.message_key(),
            Self::AlreadyExists(_) => "workspace.error.already_exists",
            Self::NotFound(_) => "workspace.error.not_found",
            Self::IntoItself(_) => "workspace.error.into_itself",
            Self::Io { .. } => "workspace.error.io",
            Self::Trash { .. } => "workspace.error.trash",
            Self::NothingToUndo => "workspace.error.nothing_to_undo",
            Self::UndoConflict(_) => "workspace.error.undo_conflict",
            Self::UndoUnavailable => "workspace.error.undo_unavailable",
        }
    }

    fn io(path: &Path, e: &io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound => Self::NotFound(path.to_path_buf()),
            io::ErrorKind::AlreadyExists => Self::AlreadyExists(path.to_path_buf()),
            kind => Self::Io {
                path: path.to_path_buf(),
                kind,
                message: e.to_string(),
            },
        }
    }
}

/// A completed operation that can be undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOperation {
    /// New File / New Folder.
    Created {
        /// The new entry.
        path: PathBuf,
    },
    /// Rename.
    Renamed {
        /// Old path.
        from: PathBuf,
        /// New path.
        to: PathBuf,
    },
    /// Duplicate.
    Duplicated {
        /// Original.
        source: PathBuf,
        /// The copy.
        copy: PathBuf,
    },
    /// Move To… / tree drag.
    Moved {
        /// `(from, to)` pairs.
        moves: Vec<(PathBuf, PathBuf)>,
    },
    /// Delete to the trash.
    Trashed {
        /// Original location.
        path: PathBuf,
    },
}

/// The system trash, abstracted so tests never touch the user's trash.
pub trait TrashBackend {
    /// Moves `path` to the trash.
    ///
    /// # Errors
    /// Returns the backend's message.
    fn delete(&self, path: &Path) -> Result<(), String>;
    /// Whether [`restore`](Self::restore) is supported.
    fn can_restore(&self) -> bool;
    /// Restores the most recently trashed item that came from `original`.
    ///
    /// # Errors
    /// Returns the backend's message.
    fn restore(&self, original: &Path) -> Result<(), String>;
}

/// The operating system's trash / recycle bin.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemTrash;

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
impl TrashBackend for SystemTrash {
    fn delete(&self, path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|e| e.to_string())
    }

    fn can_restore(&self) -> bool {
        true
    }

    fn restore(&self, original: &Path) -> Result<(), String> {
        let case = PathCase::native();
        let wanted = path_key(original, case);
        let items = trash::os_limited::list().map_err(|e| e.to_string())?;
        let item = items
            .into_iter()
            .filter(|item| path_key(&item.original_path(), case) == wanted)
            .max_by_key(|item| item.time_deleted)
            .ok_or_else(|| format!("{} is not in the trash", original.display()))?;
        trash::os_limited::restore_all([item]).map_err(|e| e.to_string())
    }
}

#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
)))]
impl TrashBackend for SystemTrash {
    fn delete(&self, path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|e| e.to_string())
    }

    fn can_restore(&self) -> bool {
        false
    }

    fn restore(&self, _original: &Path) -> Result<(), String> {
        Err("restoring from the trash is not supported on this platform".into())
    }
}

/// Why a source of a move is left where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveSkip {
    /// Dropped onto itself.
    OntoItself,
    /// Dropped into one of its own sub-folders.
    IntoOwnSubfolder,
    /// Already in the target folder.
    AlreadyThere,
}

/// The lexical plan of a move: what goes where and what is left alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovePlan {
    /// `(from, to)` pairs to perform.
    pub moves: Vec<(PathBuf, PathBuf)>,
    /// Sources that stay where they are.
    pub skipped: Vec<(PathBuf, MoveSkip)>,
}

fn identity(path: &Path) -> String {
    let normalized = normalize_path(path).unwrap_or_else(|| path.to_path_buf());
    path_key(&normalized, PathCase::native())
}

fn is_same_or_inside(path: &Path, ancestor: &Path) -> bool {
    let path = normalize_path(path).unwrap_or_else(|| path.to_path_buf());
    let ancestor = normalize_path(ancestor).unwrap_or_else(|| ancestor.to_path_buf());
    let case = PathCase::native();
    let mut current = Some(path.as_path());
    let wanted = path_key(&ancestor, case);
    while let Some(p) = current {
        if path_key(p, case) == wanted {
            return true;
        }
        current = p.parent();
    }
    false
}

/// Plans moving `sources` into `target_dir` (tree drag, Move To…). Dropping
/// an entry onto itself or into one of its own sub-folders does nothing, and
/// neither does dropping it into the folder it is already in.
#[must_use]
pub fn plan_move(sources: &[PathBuf], target_dir: &Path) -> MovePlan {
    let mut plan = MovePlan::default();
    for source in sources {
        let skip = if identity(source) == identity(target_dir) {
            Some(MoveSkip::OntoItself)
        } else if is_same_or_inside(target_dir, source) {
            Some(MoveSkip::IntoOwnSubfolder)
        } else if source
            .parent()
            .is_some_and(|p| identity(p) == identity(target_dir))
        {
            Some(MoveSkip::AlreadyThere)
        } else {
            None
        };
        match (skip, source.file_name()) {
            (Some(reason), _) => plan.skipped.push((source.clone(), reason)),
            (None, Some(name)) => plan.moves.push((source.clone(), target_dir.join(name))),
            (None, None) => plan.skipped.push((source.clone(), MoveSkip::OntoItself)),
        }
    }
    plan
}

fn exists_no_follow(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// The first free name in `dir`: `stem.ext`, then `stem 2.ext`, `stem 3.ext`…
/// (`ext` without a dot; empty for none).
#[must_use]
pub fn unique_name(dir: &Path, stem: &str, ext: &str) -> String {
    let compose = |n: u32| {
        let base = if n <= 1 {
            stem.to_owned()
        } else {
            format!("{stem} {n}")
        };
        if ext.is_empty() {
            base
        } else {
            format!("{base}.{ext}")
        }
    };
    let mut n = 1;
    loop {
        let name = compose(n);
        if !exists_no_follow(&dir.join(&name)) || n == u32::MAX {
            return name;
        }
        n += 1;
    }
}

fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = fs::metadata(src)?;
    if meta.is_dir() {
        // A linked folder is not followed, which rules out copy cycles.
        if fs::symlink_metadata(src)?.file_type().is_symlink() {
            return Ok(());
        }
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        if exists_no_follow(dst) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        fs::copy(src, dst).map(|_| ())
    }
}

fn remove_any(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Renames, falling back to copy + delete across volumes.
fn move_path(from: &Path, to: &Path) -> Result<(), FileOpError> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            if let Err(e) = copy_recursive(from, to) {
                // Remove the partial copy; the source is untouched.
                let _ = remove_any(to);
                return Err(FileOpError::io(to, &e));
            }
            remove_any(from).map_err(|e| FileOpError::io(from, &e))
        }
        Err(e) => Err(FileOpError::io(from, &e)),
    }
}

/// File-system operations with a one-step undo.
#[derive(Debug, Default)]
pub struct FileOps<T: TrashBackend = SystemTrash> {
    trash: T,
    last: Option<FileOperation>,
}

impl FileOps<SystemTrash> {
    /// Operations using the system trash.
    #[must_use]
    pub fn new() -> Self {
        Self::with_trash(SystemTrash)
    }
}

impl<T: TrashBackend> FileOps<T> {
    /// Operations using a specific trash backend.
    #[must_use]
    pub const fn with_trash(trash: T) -> Self {
        Self { trash, last: None }
    }

    /// The operation "Undo Last File Operation" would revert.
    #[must_use]
    pub const fn last_operation(&self) -> Option<&FileOperation> {
        self.last.as_ref()
    }

    /// Whether "Undo Last File Operation" is available.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        match &self.last {
            None => false,
            Some(FileOperation::Trashed { .. }) => self.trash.can_restore(),
            Some(_) => true,
        }
    }

    /// New File: creates an empty file named `name` in `dir`.
    ///
    /// # Errors
    /// Invalid name, existing target or I/O failure.
    pub fn create_file(&mut self, dir: &Path, name: &str) -> Result<PathBuf, FileOpError> {
        validate_name(name)?;
        let path = dir.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| FileOpError::io(&path, &e))?;
        self.last = Some(FileOperation::Created { path: path.clone() });
        Ok(path)
    }

    /// New File with the default name: `untitled` (the localized "Untitled")
    /// plus an incrementing number on clashes, with extension `ext` (from the
    /// "Default file type" preference, without the dot).
    ///
    /// # Errors
    /// I/O failure.
    pub fn create_untitled_file(
        &mut self,
        dir: &Path,
        untitled: &str,
        ext: &str,
    ) -> Result<PathBuf, FileOpError> {
        // Retry when another process takes the name between check and create.
        for _ in 0..16 {
            match self.create_file(dir, &unique_name(dir, untitled, ext)) {
                Err(FileOpError::AlreadyExists(_)) => {}
                other => return other,
            }
        }
        Err(FileOpError::AlreadyExists(dir.join(untitled)))
    }

    /// New Folder.
    ///
    /// # Errors
    /// Invalid name, existing target or I/O failure.
    pub fn create_folder(&mut self, dir: &Path, name: &str) -> Result<PathBuf, FileOpError> {
        validate_name(name)?;
        let path = dir.join(name);
        fs::create_dir(&path).map_err(|e| FileOpError::io(&path, &e))?;
        self.last = Some(FileOperation::Created { path: path.clone() });
        Ok(path)
    }

    /// Rename in place. A change of letter case only is allowed on
    /// case-insensitive file systems.
    ///
    /// # Errors
    /// Invalid name, existing target, missing source or I/O failure.
    pub fn rename(&mut self, path: &Path, new_name: &str) -> Result<PathBuf, FileOpError> {
        validate_name(new_name)?;
        if !exists_no_follow(path) {
            return Err(FileOpError::NotFound(path.to_path_buf()));
        }
        let parent = path.parent().unwrap_or_else(|| Path::new(""));
        let to = parent.join(new_name);
        if to == path {
            return Ok(to);
        }
        if exists_no_follow(&to) && identity(&to) != identity(path) {
            return Err(FileOpError::AlreadyExists(to));
        }
        fs::rename(path, &to).map_err(|e| FileOpError::io(path, &e))?;
        self.last = Some(FileOperation::Renamed {
            from: path.to_path_buf(),
            to: to.clone(),
        });
        Ok(to)
    }

    /// Duplicate: copies a file or folder next to itself as
    /// "`name` `copy_label`" (the localized "copy"), numbered on clashes. A
    /// container keeps its extension.
    ///
    /// # Errors
    /// Missing source or I/O failure.
    pub fn duplicate(&mut self, path: &Path, copy_label: &str) -> Result<PathBuf, FileOpError> {
        let meta = fs::metadata(path).map_err(|e| FileOpError::io(path, &e))?;
        let parent = path.parent().unwrap_or_else(|| Path::new(""));
        let plain_dir = meta.is_dir() && crate::file_types::container_kind(path).is_none();
        let (stem, ext) = if plain_dir {
            (file_name(path), String::new())
        } else {
            (
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path.extension()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        };
        let name = unique_name(parent, &format!("{stem} {copy_label}"), &ext);
        let copy = parent.join(name);
        if let Err(e) = copy_recursive(path, &copy) {
            let _ = remove_any(&copy);
            return Err(FileOpError::io(&copy, &e));
        }
        self.last = Some(FileOperation::Duplicated {
            source: path.to_path_buf(),
            copy: copy.clone(),
        });
        Ok(copy)
    }

    /// Move To… and tree drag: moves `sources` into `target_dir` following
    /// [`plan_move`]. Nothing is moved when any destination already exists; if
    /// a move fails midway the completed ones are reverted. Returns the moves
    /// performed (empty when the drop does nothing).
    ///
    /// # Errors
    /// Existing destination, missing source or I/O failure.
    pub fn move_to(
        &mut self,
        sources: &[PathBuf],
        target_dir: &Path,
    ) -> Result<Vec<(PathBuf, PathBuf)>, FileOpError> {
        let plan = plan_move(sources, target_dir);
        if plan.moves.is_empty() {
            return Ok(Vec::new());
        }
        if !fs::metadata(target_dir).is_ok_and(|m| m.is_dir()) {
            return Err(FileOpError::NotFound(target_dir.to_path_buf()));
        }
        let mut seen = std::collections::HashSet::new();
        for (from, to) in &plan.moves {
            if !exists_no_follow(from) {
                return Err(FileOpError::NotFound(from.clone()));
            }
            if exists_no_follow(to) || !seen.insert(identity(to)) {
                return Err(FileOpError::AlreadyExists(to.clone()));
            }
        }
        let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (from, to) in &plan.moves {
            if let Err(e) = move_path(from, to) {
                for (f, t) in done.iter().rev() {
                    let _ = move_path(t, f);
                }
                return Err(e);
            }
            done.push((from.clone(), to.clone()));
        }
        self.last = Some(FileOperation::Moved {
            moves: done.clone(),
        });
        Ok(done)
    }

    /// Delete (default): moves the entry to the system trash.
    ///
    /// # Errors
    /// Missing source or trash failure.
    pub fn move_to_trash(&mut self, path: &Path) -> Result<(), FileOpError> {
        if !exists_no_follow(path) {
            return Err(FileOpError::NotFound(path.to_path_buf()));
        }
        self.trash
            .delete(path)
            .map_err(|message| FileOpError::Trash {
                path: path.to_path_buf(),
                message,
            })?;
        self.last = Some(FileOperation::Trashed {
            path: path.to_path_buf(),
        });
        Ok(())
    }

    /// Delete Permanently (after its separate confirmation). Cannot be undone,
    /// so the undo slot is cleared.
    ///
    /// # Errors
    /// Missing source or I/O failure.
    pub fn delete_permanently(&mut self, path: &Path) -> Result<(), FileOpError> {
        remove_any(path).map_err(|e| FileOpError::io(path, &e))?;
        self.last = None;
        Ok(())
    }

    /// Undo Last File Operation. Refuses (and keeps the operation) when the
    /// files changed so that undoing would overwrite something.
    ///
    /// # Errors
    /// Nothing to undo, conflicting state, unsupported restore or I/O failure.
    pub fn undo(&mut self) -> Result<FileOperation, FileOpError> {
        let op = self.last.take().ok_or(FileOpError::NothingToUndo)?;
        match self.revert(&op) {
            Ok(()) => Ok(op),
            Err(e) => {
                self.last = Some(op);
                Err(e)
            }
        }
    }

    fn revert(&self, op: &FileOperation) -> Result<(), FileOpError> {
        let trash = |path: &Path| {
            if !exists_no_follow(path) {
                return Err(FileOpError::UndoConflict(path.to_path_buf()));
            }
            self.trash
                .delete(path)
                .map_err(|message| FileOpError::Trash {
                    path: path.to_path_buf(),
                    message,
                })
        };
        match op {
            // Created and duplicated entries may have been edited since, so
            // they go to the trash rather than being destroyed.
            FileOperation::Created { path } => trash(path),
            FileOperation::Duplicated { copy, .. } => trash(copy),
            FileOperation::Renamed { from, to } => {
                if !exists_no_follow(to) {
                    return Err(FileOpError::UndoConflict(to.clone()));
                }
                if exists_no_follow(from) && identity(from) != identity(to) {
                    return Err(FileOpError::UndoConflict(from.clone()));
                }
                fs::rename(to, from).map_err(|e| FileOpError::io(to, &e))
            }
            FileOperation::Moved { moves } => {
                for (from, to) in moves {
                    if !exists_no_follow(to) {
                        return Err(FileOpError::UndoConflict(to.clone()));
                    }
                    if exists_no_follow(from) {
                        return Err(FileOpError::UndoConflict(from.clone()));
                    }
                }
                let mut done: Vec<(&PathBuf, &PathBuf)> = Vec::new();
                for (from, to) in moves.iter().rev() {
                    if let Err(e) = move_path(to, from) {
                        for (f, t) in done.iter().rev() {
                            let _ = move_path(f, t);
                        }
                        return Err(e);
                    }
                    done.push((from, to));
                }
                Ok(())
            }
            FileOperation::Trashed { path } => {
                if !self.trash.can_restore() {
                    return Err(FileOpError::UndoUnavailable);
                }
                if exists_no_follow(path) {
                    return Err(FileOpError::UndoConflict(path.clone()));
                }
                self.trash
                    .restore(path)
                    .map_err(|message| FileOpError::Trash {
                        path: path.clone(),
                        message,
                    })
            }
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use std::cell::RefCell;

    /// A trash that keeps items in a private folder.
    #[derive(Debug)]
    struct FolderTrash {
        dir: PathBuf,
        items: RefCell<Vec<(PathBuf, PathBuf)>>,
        restorable: bool,
    }

    impl FolderTrash {
        fn new(dir: PathBuf, restorable: bool) -> Self {
            fs::create_dir_all(&dir).unwrap();
            Self {
                dir,
                items: RefCell::new(Vec::new()),
                restorable,
            }
        }
    }

    impl TrashBackend for FolderTrash {
        fn delete(&self, path: &Path) -> Result<(), String> {
            let n = self.items.borrow().len();
            let slot = self.dir.join(n.to_string());
            fs::rename(path, &slot).map_err(|e| e.to_string())?;
            self.items.borrow_mut().push((path.to_path_buf(), slot));
            Ok(())
        }
        fn can_restore(&self) -> bool {
            self.restorable
        }
        fn restore(&self, original: &Path) -> Result<(), String> {
            let mut items = self.items.borrow_mut();
            let idx = items
                .iter()
                .rposition(|(o, _)| o == original)
                .ok_or("missing")?;
            let (o, slot) = items.remove(idx);
            fs::rename(slot, o).map_err(|e| e.to_string())
        }
    }

    fn setup() -> (tempfile::TempDir, PathBuf, FileOps<FolderTrash>) {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("ws");
        fs::create_dir(&ws).unwrap();
        let ops = FileOps::with_trash(FolderTrash::new(dir.path().join("trash"), true));
        (dir, ws, ops)
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                out.push(
                    p.strip_prefix(dir)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
                if p.is_dir() {
                    stack.push(p);
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn name_rules_per_platform() {
        use NamePlatform::*;
        assert_eq!(validate_name_for("", Linux), Err(NameError::Empty));
        assert_eq!(validate_name_for("..", Linux), Err(NameError::DotName));
        assert_eq!(
            validate_name_for("a/b", Linux),
            Err(NameError::InvalidCharacter('/'))
        );
        assert_eq!(validate_name_for("a:b", Linux), Ok(()));
        assert_eq!(
            validate_name_for("a:b", MacOs),
            Err(NameError::InvalidCharacter(':'))
        );
        assert_eq!(
            validate_name_for("a?b", Windows),
            Err(NameError::InvalidCharacter('?'))
        );
        assert_eq!(
            validate_name_for("a\u{1}", Windows),
            Err(NameError::InvalidCharacter('\u{1}'))
        );
        assert_eq!(
            validate_name_for("con.md", Windows),
            Err(NameError::Reserved)
        );
        assert_eq!(validate_name_for("LPT1", Windows), Err(NameError::Reserved));
        assert_eq!(validate_name_for("console.md", Windows), Ok(()));
        assert_eq!(
            validate_name_for("a.", Windows),
            Err(NameError::TrailingDotOrSpace)
        );
        assert_eq!(validate_name_for("a.", Linux), Ok(()));
        assert_eq!(
            validate_name_for(&"字".repeat(100), Linux),
            Err(NameError::TooLong)
        );
        assert_eq!(validate_name_for(&"字".repeat(100), Windows), Ok(()));
        assert_eq!(validate_name_for("笔记 1.md", Windows), Ok(()));
    }

    #[test]
    fn untitled_files_are_numbered() {
        let (_d, ws, mut ops) = setup();
        let a = ops.create_untitled_file(&ws, "Untitled", "md").unwrap();
        let b = ops.create_untitled_file(&ws, "Untitled", "md").unwrap();
        let c = ops.create_untitled_file(&ws, "Untitled", "").unwrap();
        assert_eq!(file_name(&a), "Untitled.md");
        assert_eq!(file_name(&b), "Untitled 2.md");
        assert_eq!(file_name(&c), "Untitled");
        assert_eq!(
            ops.create_file(&ws, "Untitled.md"),
            Err(FileOpError::AlreadyExists(a))
        );
        assert!(matches!(
            ops.create_folder(&ws, "a/b"),
            Err(FileOpError::InvalidName(_))
        ));
    }

    #[test]
    fn rename_never_overwrites_and_allows_case_change() {
        let (_d, ws, mut ops) = setup();
        fs::write(ws.join("a.md"), "a").unwrap();
        fs::write(ws.join("b.md"), "b").unwrap();
        assert_eq!(
            ops.rename(&ws.join("a.md"), "b.md"),
            Err(FileOpError::AlreadyExists(ws.join("b.md")))
        );
        let to = ops.rename(&ws.join("a.md"), "A.md").unwrap();
        assert_eq!(listing(&ws), ["A.md", "b.md"]);
        ops.undo().unwrap();
        assert_eq!(listing(&ws), ["a.md", "b.md"]);
        assert_eq!(file_name(&to), "A.md");
    }

    #[test]
    fn duplicate_files_folders_and_containers() {
        let (_d, ws, mut ops) = setup();
        fs::write(ws.join("n.md"), "n").unwrap();
        fs::create_dir_all(ws.join("dir/sub")).unwrap();
        fs::write(ws.join("dir/sub/x.md"), "x").unwrap();
        fs::create_dir_all(ws.join("D.textbundle")).unwrap();
        fs::write(ws.join("D.textbundle/text.md"), "t").unwrap();
        ops.duplicate(&ws.join("n.md"), "copy").unwrap();
        ops.duplicate(&ws.join("n.md"), "copy").unwrap();
        ops.duplicate(&ws.join("dir"), "copy").unwrap();
        ops.duplicate(&ws.join("D.textbundle"), "copy").unwrap();
        assert_eq!(
            listing(&ws),
            [
                "D copy.textbundle",
                "D copy.textbundle/text.md",
                "D.textbundle",
                "D.textbundle/text.md",
                "dir",
                "dir copy",
                "dir copy/sub",
                "dir copy/sub/x.md",
                "dir/sub",
                "dir/sub/x.md",
                "n copy 2.md",
                "n copy.md",
                "n.md",
            ]
        );
        assert_eq!(fs::read_to_string(ws.join("n copy 2.md")).unwrap(), "n");
    }

    #[test]
    fn tree_drag_onto_itself_or_own_subfolder_does_nothing() {
        let (_d, ws, mut ops) = setup();
        fs::create_dir_all(ws.join("a/b")).unwrap();
        fs::write(ws.join("x.md"), "x").unwrap();
        let a = ws.join("a");
        let plan = plan_move(std::slice::from_ref(&a), &a);
        assert_eq!(plan.skipped, [(a.clone(), MoveSkip::OntoItself)]);
        let plan = plan_move(std::slice::from_ref(&a), &ws.join("a/b"));
        assert_eq!(plan.skipped, [(a.clone(), MoveSkip::IntoOwnSubfolder)]);
        let plan = plan_move(std::slice::from_ref(&a), &ws);
        assert_eq!(plan.skipped, [(a.clone(), MoveSkip::AlreadyThere)]);
        // A sibling whose name only starts with the source name is fine.
        let plan = plan_move(&[ws.join("a")], &ws.join("ab"));
        assert_eq!(plan.moves.len(), 1);
        assert!(
            ops.move_to(std::slice::from_ref(&a), &ws.join("a/b"))
                .unwrap()
                .is_empty()
        );
        assert!(ops.last_operation().is_none());
        let before = listing(&ws);
        // Mixed drop: the valid source moves, the invalid one stays.
        let moved = ops
            .move_to(&[ws.join("x.md"), a.clone()], &ws.join("a/b"))
            .unwrap();
        assert_eq!(moved, [(ws.join("x.md"), ws.join("a/b/x.md"))]);
        ops.undo().unwrap();
        assert_eq!(listing(&ws), before);
    }

    #[test]
    fn move_refuses_conflicts_without_moving_anything() {
        let (_d, ws, mut ops) = setup();
        fs::create_dir_all(ws.join("t")).unwrap();
        fs::write(ws.join("a.md"), "a").unwrap();
        fs::write(ws.join("b.md"), "b").unwrap();
        fs::write(ws.join("t/b.md"), "old").unwrap();
        let err = ops
            .move_to(&[ws.join("a.md"), ws.join("b.md")], &ws.join("t"))
            .unwrap_err();
        assert_eq!(err, FileOpError::AlreadyExists(ws.join("t/b.md")));
        assert!(ws.join("a.md").exists());
        assert_eq!(fs::read_to_string(ws.join("t/b.md")).unwrap(), "old");
    }

    // F15: undoing the last file operation is separate from text history.
    #[test]
    fn f15_undo_last_file_operation() {
        let (_d, ws, mut ops) = setup();
        assert_eq!(ops.undo(), Err(FileOpError::NothingToUndo));
        let f = ops.create_file(&ws, "new.md").unwrap();
        assert!(ops.can_undo());
        ops.undo().unwrap();
        assert!(!f.exists());
        assert!(!ops.can_undo());

        fs::write(ws.join("doc.md"), "keep").unwrap();
        ops.move_to_trash(&ws.join("doc.md")).unwrap();
        assert!(!ws.join("doc.md").exists());
        let undone = ops.undo().unwrap();
        assert_eq!(
            undone,
            FileOperation::Trashed {
                path: ws.join("doc.md")
            }
        );
        assert_eq!(fs::read_to_string(ws.join("doc.md")).unwrap(), "keep");

        // A conflicting state is refused and the operation is kept.
        ops.rename(&ws.join("doc.md"), "renamed.md").unwrap();
        fs::write(ws.join("doc.md"), "other").unwrap();
        assert_eq!(
            ops.undo(),
            Err(FileOpError::UndoConflict(ws.join("doc.md")))
        );
        assert!(ops.can_undo());
        fs::remove_file(ws.join("doc.md")).unwrap();
        ops.undo().unwrap();
        assert_eq!(fs::read_to_string(ws.join("doc.md")).unwrap(), "keep");

        // Permanent deletion is not undoable.
        ops.duplicate(&ws.join("doc.md"), "copy").unwrap();
        ops.delete_permanently(&ws.join("doc copy.md")).unwrap();
        assert!(!ops.can_undo());
        assert!(!ws.join("doc copy.md").exists());
    }

    #[test]
    fn trash_restore_unavailable_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut ops = FileOps::with_trash(FolderTrash::new(dir.path().join("t"), false));
        let f = dir.path().join("x.md");
        fs::write(&f, "x").unwrap();
        ops.move_to_trash(&f).unwrap();
        assert!(!ops.can_undo());
        assert_eq!(ops.undo(), Err(FileOpError::UndoUnavailable));
    }
}
