//! Code shared by the Unix platforms (Linux and macOS).

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::{Endpoint, SocketName};

/// `sun_path` capacity is 104 bytes on macOS and 108 on Linux, including the
/// terminating NUL.
#[cfg(target_os = "macos")]
const MAX_SOCKET_PATH: usize = 103;
#[cfg(target_os = "linux")]
const MAX_SOCKET_PATH: usize = 107;

pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    path.as_os_str().as_bytes().to_vec()
}

pub(crate) fn decode_path(bytes: &[u8]) -> Option<PathBuf> {
    Some(PathBuf::from(OsString::from_vec(bytes.to_vec())))
}

/// The current user's ID, derived without `unsafe` from an object the
/// process owns (`/proc/self` on Linux, the home directory otherwise).
pub(super) fn current_uid() -> io::Result<u32> {
    if let Ok(meta) = std::fs::metadata("/proc/self") {
        return Ok(meta.uid());
    }
    let home = std::env::var_os("HOME")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    Ok(std::fs::metadata(home)?.uid())
}

/// Builds the endpoint inside `dir`. `uid` is part of the file names so that
/// a shared directory (such as `/tmp`) still yields per-user names.
pub(super) fn endpoint_in(dir: &Path, app_id: &str, uid: u32) -> io::Result<Endpoint> {
    let socket = dir.join(format!("{app_id}-{uid}.sock"));
    if socket.as_os_str().len() > MAX_SOCKET_PATH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "single-instance socket path is too long",
        ));
    }
    Ok(Endpoint {
        lock_path: dir.join(format!("{app_id}-{uid}.lock")),
        socket: SocketName::File(socket),
    })
}

/// Removes a socket file left behind by a primary that exited without
/// cleaning up. Only called while holding the single-instance lock, so no
/// live primary can own the file. Refuses to delete anything that is not a
/// socket.
pub(crate) fn remove_stale_socket(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => std::fs::remove_file(path),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "single-instance socket path is occupied by a non-socket file",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
