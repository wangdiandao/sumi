//! Linux specifics.

use std::io;
use std::path::PathBuf;

use super::Endpoint;
use super::unix::{current_uid, endpoint_in};

/// Per-user endpoint in `$XDG_RUNTIME_DIR` (private to the user and cleared
/// at logout), falling back to the temporary directory with the user ID in
/// the file names.
pub(crate) fn endpoint(app_id: &str) -> io::Result<Endpoint> {
    let uid = current_uid()?;
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute() && d.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    endpoint_in(&dir, app_id, uid)
}
