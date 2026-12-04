//! macOS specifics.

use std::io;

use super::Endpoint;
use super::unix::{current_uid, endpoint_in};

/// Per-user endpoint in `$TMPDIR` (a per-user directory under
/// `/var/folders`), with the user ID in the file names in case `$TMPDIR`
/// points at a shared directory.
pub(crate) fn endpoint(app_id: &str) -> io::Result<Endpoint> {
    let uid = current_uid()?;
    endpoint_in(&std::env::temp_dir(), app_id, uid)
}
