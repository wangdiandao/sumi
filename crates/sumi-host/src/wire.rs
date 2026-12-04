//! Wire format for forwarding a [`LaunchRequest`] to the primary instance.
//!
//! Request frame (all integers little-endian):
//!
//! | Field | Size | Value |
//! | --- | --- | --- |
//! | magic | 4 | `SUMI` |
//! | version | 1 | [`VERSION`] |
//! | kind | 1 | `1` = launch request |
//! | payload length | 4 | at most [`MAX_PAYLOAD`] |
//! | flags | 1 | bit 0 = new window; other bits MUST be 0 |
//! | path count | 4 | at most [`MAX_PATHS`] |
//! | per path: length + bytes | 4 + n | platform-native path encoding |
//!
//! Reply: one byte, [`Reply`]. Anything that does not match exactly
//! (unknown magic, version or kind, unknown flags, trailing bytes, empty,
//! relative or NUL-containing paths) is rejected; there is no best-effort
//! fallback (`docs/design/workspace.md#errors-subscriptions`).

use std::io::{self, Read, Write};
use std::path::PathBuf;

use crate::launch::LaunchRequest;
use crate::platform::{decode_path, encode_path};

const MAGIC: &[u8; 4] = b"SUMI";
/// Protocol version.
pub(crate) const VERSION: u8 = 1;
const KIND_LAUNCH: u8 = 1;
const FLAG_NEW_WINDOW: u8 = 1;
/// Maximum payload size in bytes.
pub(crate) const MAX_PAYLOAD: u32 = 1 << 20;
/// Maximum number of forwarded paths.
pub(crate) const MAX_PATHS: u32 = 4096;
const HEADER_LEN: usize = 10;

/// One-byte reply from the primary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Reply {
    /// The request was validated and handed to the application.
    Accepted = 0,
    /// Unknown magic, protocol version or message kind.
    Unsupported = 1,
    /// The payload exceeds [`MAX_PAYLOAD`] or [`MAX_PATHS`].
    TooLarge = 2,
    /// Malformed fields.
    Malformed = 3,
}

impl Reply {
    pub(crate) fn from_byte(b: u8) -> Option<Self> {
        Some(match b {
            0 => Self::Accepted,
            1 => Self::Unsupported,
            2 => Self::TooLarge,
            3 => Self::Malformed,
            _ => return None,
        })
    }
}

/// Why a frame could not be read.
#[derive(Debug)]
pub(crate) enum ReadError {
    /// Transport failure (including a peer that disconnects early).
    Io,
    /// The frame is invalid; the given reply is sent back.
    Rejected(Reply),
}

impl From<io::Error> for ReadError {
    fn from(_: io::Error) -> Self {
        Self::Io
    }
}

/// Encodes a request frame.
pub(crate) fn encode_request(request: &LaunchRequest) -> io::Result<Vec<u8>> {
    let too_large = || io::Error::new(io::ErrorKind::InvalidInput, "launch request too large");
    let count = u32::try_from(request.paths.len()).map_err(|_| too_large())?;
    if count > MAX_PATHS {
        return Err(too_large());
    }
    let mut payload = Vec::new();
    payload.push(if request.new_window {
        FLAG_NEW_WINDOW
    } else {
        0
    });
    payload.extend_from_slice(&count.to_le_bytes());
    for path in &request.paths {
        let bytes = encode_path(path);
        let len = u32::try_from(bytes.len()).map_err(|_| too_large())?;
        payload.extend_from_slice(&len.to_le_bytes());
        payload.extend_from_slice(&bytes);
    }
    let len = u32::try_from(payload.len()).map_err(|_| too_large())?;
    if len > MAX_PAYLOAD {
        return Err(too_large());
    }
    let mut frame = Vec::with_capacity(HEADER_LEN + payload.len());
    frame.extend_from_slice(MAGIC);
    frame.push(VERSION);
    frame.push(KIND_LAUNCH);
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Reads and validates one request frame.
pub(crate) fn read_request(r: &mut impl Read) -> Result<LaunchRequest, ReadError> {
    let mut header = [0u8; HEADER_LEN];
    r.read_exact(&mut header)?;
    if &header[..4] != MAGIC || header[4] != VERSION || header[5] != KIND_LAUNCH {
        return Err(ReadError::Rejected(Reply::Unsupported));
    }
    let len = u32::from_le_bytes([header[6], header[7], header[8], header[9]]);
    if len > MAX_PAYLOAD {
        return Err(ReadError::Rejected(Reply::TooLarge));
    }
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload)?;
    decode_payload(&payload).map_err(ReadError::Rejected)
}

/// Decodes and validates a request payload.
pub(crate) fn decode_payload(payload: &[u8]) -> Result<LaunchRequest, Reply> {
    let mut cur = Cursor(payload);
    let flags = cur.take(1)?[0];
    if flags & !FLAG_NEW_WINDOW != 0 {
        return Err(Reply::Malformed);
    }
    let count = cur.u32()?;
    if count > MAX_PATHS {
        return Err(Reply::TooLarge);
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    for _ in 0..count {
        let len = cur.u32()?;
        let bytes = cur.take(len as usize)?;
        paths.push(validate_path(bytes)?);
    }
    if !cur.0.is_empty() {
        return Err(Reply::Malformed);
    }
    Ok(LaunchRequest {
        paths,
        new_window: flags & FLAG_NEW_WINDOW != 0,
    })
}

fn validate_path(bytes: &[u8]) -> Result<PathBuf, Reply> {
    let path = decode_path(bytes).ok_or(Reply::Malformed)?;
    let has_nul = if cfg!(windows) {
        bytes.as_chunks::<2>().0.contains(&[0, 0])
    } else {
        bytes.contains(&0)
    };
    if bytes.is_empty() || has_nul || !path.is_absolute() {
        return Err(Reply::Malformed);
    }
    Ok(path)
}

/// Writes a reply byte.
pub(crate) fn write_reply(w: &mut impl Write, reply: Reply) -> io::Result<()> {
    w.write_all(&[reply as u8])?;
    w.flush()
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Reply> {
        if self.0.len() < n {
            return Err(Reply::Malformed);
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn u32(&mut self) -> Result<u32, Reply> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:\\docs\\{name}"))
        } else {
            PathBuf::from(format!("/docs/{name}"))
        }
    }

    fn decode(frame: &[u8]) -> Result<LaunchRequest, Reply> {
        match read_request(&mut &frame[..]) {
            Ok(r) => Ok(r),
            Err(ReadError::Rejected(r)) => Err(r),
            Err(ReadError::Io) => Err(Reply::Malformed),
        }
    }

    #[test]
    fn round_trip() -> io::Result<()> {
        let req = LaunchRequest {
            paths: vec![abs("a.md"), abs("笔记"), abs("b c.md")],
            new_window: true,
        };
        assert_eq!(decode(&encode_request(&req)?), Ok(req));
        let empty = LaunchRequest::default();
        assert_eq!(decode(&encode_request(&empty)?), Ok(empty));
        Ok(())
    }

    #[test]
    fn rejects_unknown_magic_version_and_kind() -> io::Result<()> {
        let frame = encode_request(&LaunchRequest::default())?;
        for i in [0, 4, 5] {
            let mut bad = frame.clone();
            bad[i] ^= 0x40;
            assert_eq!(decode(&bad), Err(Reply::Unsupported), "byte {i}");
        }
        Ok(())
    }

    #[test]
    fn rejects_oversized_payload_before_reading_it() {
        let mut frame = Vec::from(&MAGIC[..]);
        frame.extend_from_slice(&[VERSION, KIND_LAUNCH]);
        frame.extend_from_slice(&(MAX_PAYLOAD + 1).to_le_bytes());
        assert_eq!(decode(&frame), Err(Reply::TooLarge));
    }

    #[test]
    fn rejects_malformed_payloads() -> io::Result<()> {
        let good = LaunchRequest {
            paths: vec![abs("a.md")],
            new_window: false,
        };
        let payload = encode_request(&good)?[HEADER_LEN..].to_vec();
        assert!(decode_payload(&payload).is_ok());

        // Unknown flag bit.
        let mut p = payload.clone();
        p[0] = 0b10;
        assert_eq!(decode_payload(&p), Err(Reply::Malformed));
        // Trailing bytes.
        let mut p = payload.clone();
        p.push(0);
        assert_eq!(decode_payload(&p), Err(Reply::Malformed));
        // Truncated.
        assert_eq!(
            decode_payload(&payload[..payload.len() - 1]),
            Err(Reply::Malformed)
        );
        // Path count larger than the data.
        let mut p = payload.clone();
        p[1..5].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(decode_payload(&p), Err(Reply::Malformed));
        // Too many paths.
        let mut p = payload.clone();
        p[1..5].copy_from_slice(&(MAX_PATHS + 1).to_le_bytes());
        assert_eq!(decode_payload(&p), Err(Reply::TooLarge));
        // Empty payload.
        assert_eq!(decode_payload(&[]), Err(Reply::Malformed));
        Ok(())
    }

    #[test]
    fn rejects_relative_empty_and_nul_paths() -> io::Result<()> {
        for bad in [
            PathBuf::from("relative.md"),
            PathBuf::new(),
            PathBuf::from(format!("{}\0x", abs("a").display())),
        ] {
            let frame = encode_request(&LaunchRequest {
                paths: vec![bad.clone()],
                new_window: false,
            })?;
            assert_eq!(decode(&frame), Err(Reply::Malformed), "{bad:?}");
        }
        Ok(())
    }

    #[test]
    fn truncated_frame_is_an_io_error() -> io::Result<()> {
        let frame = encode_request(&LaunchRequest::default())?;
        assert!(matches!(read_request(&mut &frame[..3]), Err(ReadError::Io)));
        Ok(())
    }

    #[test]
    fn reply_bytes() {
        for r in [
            Reply::Accepted,
            Reply::Unsupported,
            Reply::TooLarge,
            Reply::Malformed,
        ] {
            assert_eq!(Reply::from_byte(r as u8), Some(r));
        }
        assert_eq!(Reply::from_byte(9), None);
    }
}
