//! Verified, cancellable downloads.
//!
//! One mechanism serves installers, spelling dictionaries and upload tools:
//! stream the body to a temporary file in the destination directory while
//! hashing it, check the size and the SHA-256 the caller supplies, then
//! `sync_all` and atomically rename into place. A cancelled or failed download
//! leaves no partial file behind (the temporary file is removed on drop).

use crate::transport::require_https;
use crate::{HttpRequest, NetError, Sha256Digest, Transport};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Read buffer size for streaming downloads.
const CHUNK: usize = 64 * 1024;

/// Cooperative cancellation shared between the caller and a running task.
///
/// Cancelling is idempotent; clones observe the same flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A fresh, not-cancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub(crate) fn check(&self) -> Result<(), NetError> {
        if self.is_cancelled() {
            Err(NetError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Download progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Bytes received so far.
    pub received: u64,
    /// Total bytes, when known.
    pub total: Option<u64>,
}

/// What to download and how to verify it. Callers decide the source; this
/// crate never chooses dictionary or upload-tool URLs on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRequest {
    /// `https://` source URL.
    pub url: String,
    /// Expected SHA-256 of the complete body.
    pub sha256: Sha256Digest,
    /// Expected size in bytes, when known.
    pub size: Option<u64>,
    /// Target file name (a single path component).
    pub file_name: String,
    /// Upper bound on the body size; larger bodies are rejected.
    pub max_size: u64,
}

impl DownloadRequest {
    /// Default upper bound on a download (1 GiB).
    pub const DEFAULT_MAX_SIZE: u64 = 1 << 30;

    /// A request with no known size and the default size limit.
    #[must_use]
    pub fn new(url: impl Into<String>, sha256: Sha256Digest, file_name: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            sha256,
            size: None,
            file_name: file_name.into(),
            max_size: Self::DEFAULT_MAX_SIZE,
        }
    }

    /// Sets the expected size.
    #[must_use]
    pub fn with_size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }
}

/// Opens `url` and checks for a success status.
pub(crate) fn open(
    transport: &dyn Transport,
    request: &HttpRequest,
) -> Result<crate::HttpResponse, NetError> {
    require_https(&request.url)?;
    let response = transport.get(request)?;
    if !(200..300).contains(&response.status) {
        return Err(NetError::Status {
            status: response.status,
            url: request.url.clone(),
        });
    }
    Ok(response)
}

fn read_chunk(body: &mut dyn Read, buf: &mut [u8], url: &str) -> Result<usize, NetError> {
    loop {
        match body.read(buf) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                return Err(NetError::Transport {
                    url: url.to_owned(),
                    message: e.to_string(),
                });
            }
        }
    }
}

/// Fetches a small text resource (release metadata, checksum files) with a
/// byte limit.
pub(crate) fn fetch_text(
    transport: &dyn Transport,
    request: &HttpRequest,
    limit: u64,
    cancel: &CancelToken,
) -> Result<String, NetError> {
    cancel.check()?;
    let mut response = open(transport, request)?;
    if response.content_length.is_some_and(|len| len > limit) {
        return Err(NetError::TooLarge { limit });
    }
    let mut out = Vec::new();
    let mut buf = vec![0_u8; CHUNK];
    loop {
        cancel.check()?;
        let n = read_chunk(&mut response.body, &mut buf, &request.url)?;
        if n == 0 {
            break;
        }
        if out.len() as u64 + n as u64 > limit {
            return Err(NetError::TooLarge { limit });
        }
        out.extend_from_slice(&buf[..n]);
    }
    String::from_utf8(out).map_err(|_| NetError::InvalidResponse {
        reason: "response is not UTF-8".into(),
    })
}

/// Rejects names that are not a single, plain path component.
fn check_file_name(name: &str) -> Result<(), NetError> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control());
    if bad {
        Err(NetError::InvalidFileName {
            name: name.to_owned(),
        })
    } else {
        Ok(())
    }
}

/// Downloads `request` into `dest_dir/<file_name>` and returns the final path.
///
/// The body is streamed into a temporary file in `dest_dir` (created if
/// missing) while hashing; `progress` is called after every chunk. The file
/// appears at the target path only after the size and SHA-256 match and the
/// data is synced; an existing file of the same name is replaced atomically.
/// Cancellation is checked before the request and between chunks, and
/// returns [`NetError::Cancelled`] with no file left behind.
pub fn download_verified(
    transport: &dyn Transport,
    request: &DownloadRequest,
    dest_dir: &Path,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, NetError> {
    check_file_name(&request.file_name)?;
    require_https(&request.url)?;
    if let Some(size) = request.size
        && size > request.max_size
    {
        return Err(NetError::TooLarge {
            limit: request.max_size,
        });
    }
    cancel.check()?;
    let target = dest_dir.join(&request.file_name);
    let mut response = open(transport, &HttpRequest::get(&request.url))?;
    let total = request.size.or(response.content_length);
    if let (Some(expected), Some(announced)) = (request.size, response.content_length)
        && expected != announced
    {
        return Err(NetError::SizeMismatch {
            expected,
            actual: announced,
        });
    }
    if total.is_some_and(|t| t > request.max_size) {
        return Err(NetError::TooLarge {
            limit: request.max_size,
        });
    }
    std::fs::create_dir_all(dest_dir).map_err(|e| NetError::io(dest_dir, e))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".~sumi-download-")
        .tempfile_in(dest_dir)
        .map_err(|e| NetError::io(dest_dir, e))?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut buf = vec![0_u8; CHUNK];
    progress(Progress { received, total });
    loop {
        cancel.check()?;
        let n = read_chunk(&mut response.body, &mut buf, &request.url)?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > total.unwrap_or(request.max_size) {
            return Err(match total {
                Some(expected) => NetError::SizeMismatch {
                    expected,
                    actual: received,
                },
                None => NetError::TooLarge {
                    limit: request.max_size,
                },
            });
        }
        hasher.update(&buf[..n]);
        temp.write_all(&buf[..n])
            .map_err(|e| NetError::io(temp.path(), e))?;
        progress(Progress { received, total });
    }
    if let Some(expected) = total
        && received != expected
    {
        return Err(NetError::SizeMismatch {
            expected,
            actual: received,
        });
    }
    let actual = Sha256Digest(hasher.finalize().into());
    if actual != request.sha256 {
        return Err(NetError::ChecksumMismatch {
            file: request.file_name.clone(),
            expected: request.sha256.to_hex(),
            actual: actual.to_hex(),
        });
    }
    temp.as_file()
        .sync_all()
        .map_err(|e| NetError::io(temp.path(), e))?;
    cancel.check()?;
    temp.persist(&target)
        .map_err(|e| NetError::io(&target, e.error))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeTransport;
    use pretty_assertions::assert_eq;

    fn digest(bytes: &[u8]) -> Sha256Digest {
        Sha256Digest(Sha256::digest(bytes).into())
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    const URL: &str = "https://example.org/dict/en_GB.dic";

    #[test]
    fn downloads_verifies_and_places_atomically() {
        let body = vec![7_u8; 200_000];
        let t = FakeTransport::new().with(URL, 200, body.clone());
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("dictionaries");
        let mut seen = Vec::new();
        let req = DownloadRequest::new(URL, digest(&body), "en_GB.dic").with_size(200_000);
        let path =
            download_verified(&t, &req, &dest, &CancelToken::new(), &mut |p| seen.push(p)).unwrap();
        assert_eq!(path, dest.join("en_GB.dic"));
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert_eq!(leftovers(&dest), vec!["en_GB.dic".to_owned()]);
        assert_eq!(seen.first().map(|p| p.received), Some(0));
        assert_eq!(
            seen.last().copied(),
            Some(Progress {
                received: 200_000,
                total: Some(200_000)
            })
        );
        assert!(seen.windows(2).all(|w| w[0].received <= w[1].received));
        // Only the generic client identity goes out with the request.
        assert_eq!(t.requested(), vec![URL.to_owned()]);
    }

    #[test]
    fn replaces_existing_file() {
        let body = b"new".to_vec();
        let t = FakeTransport::new().with(URL, 200, body.clone());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.dic"), b"old").unwrap();
        let req = DownloadRequest::new(URL, digest(&body), "x.dic");
        download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(dir.path().join("x.dic")).unwrap(), body);
    }

    #[test]
    fn checksum_mismatch_leaves_nothing() {
        let t = FakeTransport::new().with(URL, 200, b"tampered".to_vec());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.dic"), b"old").unwrap();
        let req = DownloadRequest::new(URL, digest(b"original"), "x.dic");
        let err =
            download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert_eq!(err.code(), "net.checksum_mismatch");
        assert_eq!(leftovers(dir.path()), vec!["x.dic".to_owned()]);
        assert_eq!(std::fs::read(dir.path().join("x.dic")).unwrap(), b"old");
    }

    #[test]
    fn cancellation_mid_stream_leaves_nothing() {
        let body = vec![1_u8; 5 * CHUNK];
        let t = FakeTransport::new().with(URL, 200, body.clone());
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancelToken::new();
        let req = DownloadRequest::new(URL, digest(&body), "x.dic");
        let c = cancel.clone();
        let err = download_verified(&t, &req, dir.path(), &cancel, &mut |p| {
            if p.received >= 2 * CHUNK as u64 {
                c.cancel();
            }
        })
        .unwrap_err();
        assert!(matches!(err, NetError::Cancelled));
        assert!(leftovers(dir.path()).is_empty());
    }

    #[test]
    fn cancelled_before_start_sends_nothing() {
        let t = FakeTransport::new().with(URL, 200, b"x".to_vec());
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();
        cancel.cancel(); // idempotent
        let req = DownloadRequest::new(URL, digest(b"x"), "x.dic");
        let err = download_verified(&t, &req, dir.path(), &cancel, &mut |_| {}).unwrap_err();
        assert!(matches!(err, NetError::Cancelled));
        assert!(t.requested().is_empty());
    }

    #[test]
    fn size_checks() {
        let dir = tempfile::tempdir().unwrap();
        let body = vec![0_u8; 100];
        // Truncated body.
        let t = FakeTransport::new().with(URL, 200, body.clone());
        let req = DownloadRequest::new(URL, digest(&body), "a").with_size(150);
        let err =
            download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert!(matches!(err, NetError::SizeMismatch { .. }), "{err}");
        // Over the limit with unknown size.
        let t = FakeTransport::new().with_unsized(URL, 200, body.clone());
        let mut req = DownloadRequest::new(URL, digest(&body), "a");
        req.max_size = 50;
        let err =
            download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert!(matches!(err, NetError::TooLarge { limit: 50 }), "{err}");
        assert!(leftovers(dir.path()).is_empty());
    }

    #[test]
    fn rejects_bad_inputs_without_network() {
        let t = FakeTransport::new();
        let dir = tempfile::tempdir().unwrap();
        for name in ["", "..", "a/b", "a\\b", "c:x"] {
            let req = DownloadRequest::new(URL, digest(b""), name);
            let err = download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {})
                .unwrap_err();
            assert_eq!(err.code(), "net.invalid_file_name", "{name}");
        }
        let req = DownloadRequest::new("http://example.org/a", digest(b""), "a");
        let err =
            download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert_eq!(err.code(), "net.insecure_url");
        assert!(t.requested().is_empty());
    }

    #[test]
    fn http_errors_surface_as_status() {
        let t = FakeTransport::new().with(URL, 404, Vec::new());
        let dir = tempfile::tempdir().unwrap();
        let req = DownloadRequest::new(URL, digest(b""), "a");
        let err =
            download_verified(&t, &req, dir.path(), &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert!(matches!(err, NetError::Status { status: 404, .. }));
        assert!(!err.retryable());
    }
}
