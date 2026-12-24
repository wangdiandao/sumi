//! Workspace services for Sumi
//! (`docs/design/workspace.md#file-library-workspace-file-system-operations`).
//!
//! - **File types and filtering**: Markdown extensions, containers, hidden
//!   entries, excluded folders and the tree / list display modes
//!   ([`EntryFilter`]).
//! - **Scanning**: budgeted, resumable breadth-first scans
//!   ([`WorkspaceScanner`], first batch 600 files / 4000 entries) feeding the
//!   sidebar models [`FileTree`] and [`FileList`], sorted by [`SortOrder`].
//! - **Watching**: [`WorkspaceWatcher`] (system recursive watching or polling)
//!   and [`ChangeProcessor`] (re-stat, sequence numbers, own-save
//!   de-duplication).
//! - **File operations**: [`FileOps`] create / rename / duplicate / move /
//!   trash / delete with one-step undo, and [`plan_move`] for tree drags.
//! - **Containers**: `.textbundle` / `.textpack` reading and writing.
//! - **Quick Open and content search**: [`QuickOpenIndex`] and
//!   [`search_workspace`] (`docs/design/workspace.md#quick-open`,
//!   `docs/design/workspace.md#workspace-content-search`), with
//!   [`RequestGate`] / [`CancelToken`] for cancellation.
//! - **Non-Markdown files**: [`sniff_preview`] decides between the read-only
//!   code view and the system application
//!   (`docs/design/interface.md#non-markdown-file-preview`).
//! - **Recent records**: [`RecentItems`]
//!   (`docs/design/workspace.md#sorting-recent-records`).
//!
//! The crate is headless: it never touches GPUI.

mod bundle;
mod closed;
mod file_types;
mod filter;
mod fs_ops;
mod list;
mod path_identity;
mod preview;
mod quick_open;
mod recent;
mod request;
mod scan;
mod search;
mod sort;
mod tree;
mod watch;

pub use bundle::{
    ASSETS_DIR, BODY_STEM, BundleError, ExtractedTextPack, INFO_JSON, clean_unreferenced_assets,
    create_text_bundle, default_info, ensure_info, extract_textpack, find_body, repack_textpack,
    textpack_members,
};
pub use closed::ClosedFiles;
pub use file_types::{
    ContainerKind, EntryKind, FILE_LIST_MAX_BYTES, FILE_TOO_LARGE_BYTES, MARKDOWN_EXTENSIONS,
    TEXTBUNDLE_EXTENSION, TEXTPACK_EXTENSION, classify_entry, container_kind,
    is_markdown_extension, is_markdown_path, is_too_large, normalize_extension,
};
pub use filter::{
    DisplayMode, EXCLUDED_DIRECTORY_NAMES, EntryFilter, FilterError, FilterView, is_hidden_name,
};
pub use fs_ops::{
    FileOpError, FileOperation, FileOps, MovePlan, MoveSkip, NameError, NamePlatform, SystemTrash,
    TrashBackend, plan_move, unique_name, validate_name, validate_name_for,
};
pub use list::{DEFAULT_MAX_FETCH_COUNT_ON_FILE_LIST, FileList};
pub use path_identity::{PathCase, normalize_path, path_key};
pub use preview::{
    EXTERNAL_EXTENSIONS, PreviewContent, SNIFF_BYTES, is_external_extension, preview_language,
    sniff_preview,
};
pub use quick_open::{MAX_QUICK_OPEN_RESULTS, QuickOpenIndex, QuickOpenItem, quick_open_matches};
pub use recent::{
    MAX_RECENT_FILES, MAX_RECENT_FOLDERS, RECENT_SCHEMA_VERSION, RecentError, RecentItems,
    RecentKind, exists_on_disk,
};
pub use request::{CancelToken, RequestGate, RequestId, RequestTicket};
pub use scan::{
    EXCERPT_BYTES, EntryMeta, PathState, ScanBatch, ScanBudget, ScannedEntry, WorkspaceScanner,
    read_excerpt, stat_path,
};
pub use search::{
    FileMatches, LineMatch, MAX_MATCHES_PER_FILE, MAX_SEARCH_FILE_BYTES, SEARCH_REGEX_BUDGET,
    SearchError, SearchLimits, SearchQuery, SearchSummary, SkipReason, SkippedFile,
    search_workspace,
};
pub use sort::{SortFields, SortKey, SortOrder, name_cmp, natural_cmp};
pub use tree::{ApplyOutcome, FileTree, TreeNode, TreeRow};
pub use watch::{
    ChangeProcessor, POLL_DEPTH, POLL_INTERVAL, RawBatch, WatchBackend, WatchChange, WatchError,
    WorkspaceWatcher,
};
