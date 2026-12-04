//! Workspace services for Sumi.
//!
//! This slice provides the recent files and folders model
//! (`docs/design/workspace.md#sorting-recent-records`), the Quick Open index
//! (`docs/design/workspace.md#quick-open`) and workspace content search
//! (`docs/design/workspace.md#workspace-content-search`). The file tree, file
//! list scanning, file watching and file operations arrive in later versions.
//! The crate is headless: it never touches GPUI, and all file-system checks are
//! injectable so the rules can be tested without a disk.

mod path_identity;
mod quick_open;
mod recent;
mod request;
mod search;

pub use path_identity::{PathCase, normalize_path, path_key};
pub use quick_open::{MAX_QUICK_OPEN_RESULTS, QuickOpenIndex, QuickOpenItem, quick_open_matches};
pub use recent::{
    MAX_RECENT_FILES, MAX_RECENT_FOLDERS, RECENT_SCHEMA_VERSION, RecentError, RecentItems,
    RecentKind, exists_on_disk,
};
pub use request::{CancelToken, RequestGate, RequestId, RequestTicket};
pub use search::{
    FileMatches, LineMatch, MAX_MATCHES_PER_FILE, MAX_SEARCH_FILE_BYTES, SEARCH_REGEX_BUDGET,
    SearchError, SearchLimits, SearchQuery, SearchSummary, SkipReason, SkippedFile,
    search_workspace,
};
