//! Workspace services for Sumi.
//!
//! This slice provides the recent files and folders model
//! (`docs/design/workspace.md#sorting-recent-records`). The file tree, file list
//! scanning, search, file watching and file operations arrive in later versions.
//! The crate is headless: it never touches GPUI, and all file-system checks are
//! injectable so the rules can be tested without a disk.

mod path_identity;
mod recent;

pub use path_identity::{PathCase, normalize_path, path_key};
pub use recent::{
    MAX_RECENT_FILES, MAX_RECENT_FOLDERS, RECENT_SCHEMA_VERSION, RecentError, RecentItems,
    RecentKind, exists_on_disk,
};
