//! SHA-256 digests and the published checksum file formats
//! (`docs/release.md#installer-packaging`: per-asset `.sha256` files and
//! `SHA256SUMS.txt`).

use std::fmt;
use std::str::FromStr;

/// A SHA-256 digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sha256Digest(pub [u8; 32]);

/// The string is not 64 hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid SHA-256 hex digest")]
pub struct ParseDigestError;

impl Sha256Digest {
    /// Parses 64 hexadecimal digits (either case).
    pub fn from_hex(hex: &str) -> Result<Self, ParseDigestError> {
        let bytes = hex.as_bytes();
        if bytes.len() != 64 {
            return Err(ParseDigestError);
        }
        let mut out = [0_u8; 32];
        for (i, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
            let hi = nibble(pair[0]).ok_or(ParseDigestError)?;
            let lo = nibble(pair[1]).ok_or(ParseDigestError)?;
            out[i] = (hi << 4) | lo;
        }
        Ok(Self(out))
    }

    /// Lowercase hexadecimal form.
    #[must_use]
    pub fn to_hex(&self) -> String {
        self.to_string()
    }
}

fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

impl FromStr for Sha256Digest {
    type Err = ParseDigestError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_hex(s)
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

/// Finds the digest of `file_name` in checksum-file text.
///
/// Accepts the `sha256sum` format (`<hex>  <name>` or `<hex> *<name>`, one
/// entry per line, as in `SHA256SUMS.txt` and per-asset `.sha256` files) and,
/// when the text holds exactly one entry, a bare `<hex>` line or an entry
/// whose name is a path ending in `file_name`. Returns `None` when no entry
/// matches.
#[must_use]
pub fn find_checksum(text: &str, file_name: &str) -> Option<Sha256Digest> {
    let entries: Vec<(&str, Option<&str>)> = text
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| match l.split_once(char::is_whitespace) {
            Some((hex, name)) => {
                let name = name.trim_start();
                (hex, Some(name.strip_prefix('*').unwrap_or(name)))
            }
            None => (l, None),
        })
        .collect();
    let base = |name: &str| name.rsplit(['/', '\\']).next().unwrap_or(name).to_owned();
    if let Some((hex, _)) = entries
        .iter()
        .find(|(_, name)| name.is_some_and(|n| n == file_name))
    {
        return Sha256Digest::from_hex(hex).ok();
    }
    match entries.as_slice() {
        [(hex, None)] => Sha256Digest::from_hex(hex).ok(),
        [(hex, Some(name))] if base(name) == file_name => Sha256Digest::from_hex(hex).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use sha2::{Digest, Sha256};

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn hex_round_trip() {
        let d = Sha256Digest::from_hex(ABC).unwrap();
        assert_eq!(d.0, <[u8; 32]>::from(Sha256::digest(b"abc")));
        assert_eq!(d.to_hex(), ABC);
        assert_eq!(
            Sha256Digest::from_hex(&ABC.to_uppercase()).unwrap(),
            d,
            "uppercase accepted"
        );
        assert!(Sha256Digest::from_hex(&ABC[1..]).is_err());
        assert!(Sha256Digest::from_hex(&format!("{}g", &ABC[1..])).is_err());
    }

    #[test]
    fn finds_entries_in_checksum_files() {
        let d = Sha256Digest::from_hex(ABC).ok();
        let other = "0".repeat(64);
        let sums = format!(
            "{other}  Sumi-0.1.0-macos-arm64.dmg\n{ABC} *Sumi-0.1.0-windows-x64-setup.exe\n"
        );
        assert_eq!(find_checksum(&sums, "Sumi-0.1.0-windows-x64-setup.exe"), d);
        assert_eq!(find_checksum(&sums, "missing.exe"), None);
        assert_eq!(find_checksum(&format!("{ABC}\n"), "anything"), d);
        assert_eq!(find_checksum(&format!("{ABC}  dist/a.exe\n"), "a.exe"), d);
        assert_eq!(find_checksum(&format!("{ABC}  b.exe\n"), "a.exe"), None);
        assert_eq!(find_checksum("not a digest  a.exe", "a.exe"), None);
    }
}
