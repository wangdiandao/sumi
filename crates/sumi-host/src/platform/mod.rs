//! Platform specifics, isolated per operating system
//! (`docs/architecture.md#workspace-module-layout`).
//!
//! Each platform module provides:
//! - `endpoint(app_id)`: the per-user single-instance lock file and local
//!   socket name;
//! - `encode_path` / `decode_path`: a lossless native encoding of paths for
//!   forwarding (paths need not be valid Unicode).

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use interprocess::local_socket::{GenericFilePath, GenericNamespaced, Name, prelude::*};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::endpoint;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::endpoint;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use unix::{decode_path, encode_path, remove_stale_socket};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{decode_path, encode_path, endpoint, remove_stale_socket};

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
compile_error!("sumi-host supports Windows, macOS and Linux only");

/// Address of the local socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SocketName {
    /// A name in the platform namespace (Windows named pipe `\\.\pipe\…`).
    #[cfg_attr(not(windows), allow(dead_code))]
    Namespaced(OsString),
    /// A Unix-domain socket file.
    #[cfg_attr(windows, allow(dead_code))]
    File(PathBuf),
}

impl SocketName {
    /// Converts to an `interprocess` name.
    pub(crate) fn to_name(&self) -> io::Result<Name<'_>> {
        match self {
            Self::Namespaced(n) => n.as_os_str().to_ns_name::<GenericNamespaced>(),
            Self::File(p) => p.as_os_str().to_fs_name::<GenericFilePath>(),
        }
    }

    /// The socket file a crashed primary may leave behind.
    pub(crate) fn file(&self) -> Option<&Path> {
        match self {
            Self::File(p) => Some(p),
            Self::Namespaced(_) => None,
        }
    }
}

/// Per-user single-instance endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    /// Lock file; whoever holds its exclusive lock is the primary instance.
    pub(crate) lock_path: PathBuf,
    /// Local socket the primary listens on.
    pub(crate) socket: SocketName,
}

/// FNV-1a 64-bit hash, used to derive short, pipe-safe user tags. Not a
/// security measure.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn path_codec_round_trips() {
        for p in ["/a/b.md", "C:\\笔记\\x.md", "", "rel"] {
            let path = PathBuf::from(p);
            assert_eq!(decode_path(&encode_path(&path)), Some(path));
        }
    }

    #[test]
    fn endpoint_is_stable_and_app_specific() -> io::Result<()> {
        let a = endpoint("sumi")?;
        assert_eq!(a, endpoint("sumi")?);
        let b = endpoint("sumi-other")?;
        assert_ne!(a.lock_path, b.lock_path);
        assert_ne!(a.socket, b.socket);
        Ok(())
    }
}
