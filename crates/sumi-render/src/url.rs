//! URL and resource-reference classification shared by the HTML safe subset,
//! image path resolution and link following
//! (`docs/design/rendering.md#allowed-tags-attributes`,
//! `#path-resolution-priority`, `#creating-following-links`).
//!
//! Classification is purely lexical: nothing here touches the file system or
//! the network.

/// What a reference written in a document points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    /// `#anchor` inside the current document.
    Anchor,
    /// `http:` / `https:` URL.
    Web,
    /// `mailto:` address.
    Mail,
    /// `ftp:` URL.
    Ftp,
    /// `file:` URL.
    FileUrl,
    /// `data:` URL.
    Data,
    /// Absolute local path (on the host platform, plus Windows drive and UNC
    /// forms on every platform).
    AbsolutePath,
    /// Relative path (resolved against the document directory or the image
    /// root path).
    RelativePath,
    /// Any other scheme (`javascript:`, `vbscript:`, custom protocols…).
    OtherScheme,
}

impl ReferenceKind {
    /// Whether the reference is a local file system reference.
    #[must_use]
    pub fn is_local(self) -> bool {
        matches!(
            self,
            Self::FileUrl | Self::AbsolutePath | Self::RelativePath
        )
    }

    /// Whether the reference is a remote URL (`http`, `https`, `ftp`).
    #[must_use]
    pub fn is_remote(self) -> bool {
        matches!(self, Self::Web | Self::Ftp)
    }
}

/// Removes the characters browsers ignore when they look for a URL scheme:
/// leading/trailing C0 controls and spaces, and embedded tab / CR / LF.
///
/// This defeats obfuscations such as `java\tscript:` or ` javascript:`.
#[must_use]
pub fn strip_url_noise(raw: &str) -> String {
    raw.trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

/// The lowercase scheme of `url` (without `:`), if it has one.
///
/// A single ASCII letter followed by `:` is a Windows drive letter, not a
/// scheme.
#[must_use]
pub fn scheme(url: &str) -> Option<String> {
    let colon = url.find(':')?;
    let candidate = &url[..colon];
    let mut chars = candidate.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    if candidate.len() == 1 {
        return None;
    }
    Some(candidate.to_ascii_lowercase())
}

/// Whether `s` is a Windows drive path (`C:\…`, `C:/…`) or a UNC path
/// (`\\server\share`), recognised on every platform so that the meaning of a
/// document does not depend on where it is opened.
#[must_use]
pub fn is_windows_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
        || s.starts_with("\\\\")
}

/// Classifies a reference as written in the document.
#[must_use]
pub fn classify(raw: &str) -> ReferenceKind {
    let url = strip_url_noise(raw);
    if url.starts_with('#') {
        return ReferenceKind::Anchor;
    }
    if is_windows_absolute(&url) || std::path::Path::new(&url).is_absolute() {
        return ReferenceKind::AbsolutePath;
    }
    match scheme(&url).as_deref() {
        None => ReferenceKind::RelativePath,
        Some("http" | "https") => ReferenceKind::Web,
        Some("mailto") => ReferenceKind::Mail,
        Some("ftp") => ReferenceKind::Ftp,
        Some("file") => ReferenceKind::FileUrl,
        Some("data") => ReferenceKind::Data,
        Some(_) => ReferenceKind::OtherScheme,
    }
}

/// Decodes `%XX` escapes exactly once
/// (`docs/design/rendering.md#path-resolution-priority`).
///
/// Invalid escapes are kept literally, so file names containing a bare `%`
/// keep their meaning; if the decoded bytes are not UTF-8 the input is
/// returned unchanged.
#[must_use]
pub fn percent_decode_once(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).and_then(|b| hex(*b)),
                bytes.get(i + 2).and_then(|b| hex(*b)),
            )
        {
            out.push(h << 4 | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-encodes everything except ASCII alphanumerics and
/// `-._~/!$&'*+,;=:@`, so that [`percent_decode_once`] returns the input
/// exactly ("Auto escape image URL when insert").
#[must_use]
pub fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'*+,;=:@".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The origin shown on placeholder cards: `scheme://host[:port]` for URLs
/// with an authority, otherwise the reference itself.
#[must_use]
pub fn display_origin(url: &str) -> String {
    let url = strip_url_noise(url);
    let lower = url.to_ascii_lowercase();
    // Protocol-relative URLs (`//host/path`) are written by many embed codes.
    let (prefix, rest) = if let Some(rest) = url.strip_prefix("//") {
        ("https://", rest)
    } else if let Some(pos) = lower.find("://") {
        (&url[..pos + 3], &url[pos + 3..])
    } else {
        return url;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    // Drop credentials.
    let host = authority.rsplit('@').next().unwrap_or(authority);
    format!(
        "{}{}",
        prefix.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_references() {
        assert_eq!(classify("#intro"), ReferenceKind::Anchor);
        assert_eq!(classify("HTTPS://x.org"), ReferenceKind::Web);
        assert_eq!(classify("mailto:a@b.c"), ReferenceKind::Mail);
        assert_eq!(classify("file:///tmp/a.png"), ReferenceKind::FileUrl);
        assert_eq!(classify("C:\\img\\a.png"), ReferenceKind::AbsolutePath);
        assert_eq!(classify("c:/img/a.png"), ReferenceKind::AbsolutePath);
        assert_eq!(
            classify("\\\\srv\\share\\a.png"),
            ReferenceKind::AbsolutePath
        );
        assert_eq!(classify("img/a.png"), ReferenceKind::RelativePath);
        assert_eq!(classify("a:b.png"), ReferenceKind::RelativePath);
        assert_eq!(
            classify(" java\tscript:alert(1)"),
            ReferenceKind::OtherScheme
        );
        assert_eq!(classify("data:image/png;base64,AA"), ReferenceKind::Data);
    }

    #[test]
    fn decodes_once() {
        assert_eq!(percent_decode_once("my%20file.png"), "my file.png");
        assert_eq!(percent_decode_once("a%2520b"), "a%20b");
        assert_eq!(percent_decode_once("100%.png"), "100%.png");
        assert_eq!(percent_decode_once("%E5%9B%BE.png"), "图.png");
        assert_eq!(percent_decode_once("%FF.png"), "%FF.png");
    }

    #[test]
    fn encode_round_trips() {
        for s in ["a b#c%d.png", "图 片/x(1).png", "50%25.png", "q?x=1"] {
            assert_eq!(percent_decode_once(&percent_encode_path(s)), s);
        }
        assert_eq!(percent_encode_path("a b.png"), "a%20b.png");
    }

    #[test]
    fn origins() {
        assert_eq!(
            display_origin("https://user:pw@Player.Example.com:8080/v?id=1"),
            "https://player.example.com:8080"
        );
        assert_eq!(
            display_origin("//www.youtube.com/embed/x"),
            "https://www.youtube.com"
        );
        assert_eq!(display_origin("media/a.mp4"), "media/a.mp4");
    }
}
