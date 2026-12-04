//! Windows specifics.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use super::{Endpoint, SocketName, fnv1a64};

pub(crate) fn encode_path(path: &Path) -> Vec<u8> {
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub(crate) fn decode_path(bytes: &[u8]) -> Option<PathBuf> {
    let (units, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let wide: Vec<u16> = units.iter().map(|u| u16::from_le_bytes(*u)).collect();
    Some(PathBuf::from(OsString::from_wide(&wide)))
}

/// Per-user endpoint. The named-pipe namespace is machine-wide, so the pipe
/// name carries a tag derived from `USERDOMAIN\USERNAME` (or, failing that,
/// the per-user temporary directory). The lock file lives in the per-user
/// temporary directory.
pub(crate) fn endpoint(app_id: &str) -> io::Result<Endpoint> {
    let temp = std::env::temp_dir();
    let mut identity: Vec<u8> = Vec::new();
    let mut found = false;
    for var in ["USERDOMAIN", "USERNAME"] {
        if let Some(v) = std::env::var_os(var) {
            identity.extend(encode_path(Path::new(&v)));
            found = true;
        }
        identity.push(b'\\');
    }
    if !found {
        identity = encode_path(&temp);
    }
    let tag = format!("{app_id}-{:016x}", fnv1a64(&identity));
    Ok(Endpoint {
        lock_path: temp.join(format!("{tag}.lock")),
        socket: SocketName::Namespaced(OsStr::new(&tag).to_os_string()),
    })
}

/// Named pipes vanish with their last handle, so nothing can be stale.
pub(crate) fn remove_stale_socket(_path: &Path) -> io::Result<()> {
    Ok(())
}
