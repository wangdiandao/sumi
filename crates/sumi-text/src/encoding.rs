//! Encoding detection, decoding and strict encoding.
//!
//! Opening a file honours a BOM first, then strict UTF-8, then statistical
//! detection; when detection is not trustworthy the bytes are treated as UTF-8
//! (`docs/design/document.md#save-rules`). Encoding never substitutes unmappable
//! characters: it fails with the offending scalar offset instead.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use std::fmt;

/// A text encoding supported for reading and writing.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextEncoding(&'static Encoding);

impl fmt::Debug for TextEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TextEncoding").field(&self.name()).finish()
    }
}

impl Default for TextEncoding {
    fn default() -> Self {
        Self::UTF8
    }
}

impl TextEncoding {
    /// UTF-8.
    pub const UTF8: Self = Self(UTF_8);
    /// UTF-16 little endian.
    pub const UTF16LE: Self = Self(UTF_16LE);
    /// UTF-16 big endian.
    pub const UTF16BE: Self = Self(UTF_16BE);

    /// Labels offered by "File → Reopen with Encoding", in menu order.
    pub const MENU_LABELS: &'static [&'static str] = &[
        "UTF-8",
        "UTF-16LE",
        "UTF-16BE",
        "windows-1250",
        "windows-1251",
        "windows-1252",
        "windows-1253",
        "windows-1254",
        "windows-1255",
        "windows-1256",
        "windows-1257",
        "windows-1258",
        "ISO-8859-2",
        "ISO-8859-5",
        "ISO-8859-7",
        "ISO-8859-15",
        "GBK",
        "gb18030",
        "Big5",
        "Shift_JIS",
        "EUC-JP",
        "EUC-KR",
        "KOI8-R",
        "KOI8-U",
    ];

    /// Resolves a WHATWG encoding label (case-insensitive, e.g. `"gb2312"`).
    #[must_use]
    pub fn for_label(label: &str) -> Option<Self> {
        Encoding::for_label(label.trim().as_bytes()).map(Self)
    }

    /// Canonical encoding name (e.g. `"UTF-8"`, `"gb18030"`).
    #[must_use]
    pub fn name(self) -> &'static str {
        self.0.name()
    }

    /// Whether this is UTF-8, UTF-16LE or UTF-16BE.
    #[must_use]
    pub fn is_unicode(self) -> bool {
        self.0 == UTF_8 || self.0 == UTF_16LE || self.0 == UTF_16BE
    }

    /// Byte order mark for this encoding.
    #[must_use]
    pub fn bom(self) -> &'static [u8] {
        if self.0 == UTF_8 {
            b"\xEF\xBB\xBF"
        } else if self.0 == UTF_16LE {
            b"\xFF\xFE"
        } else if self.0 == UTF_16BE {
            b"\xFE\xFF"
        } else {
            b""
        }
    }

    pub(crate) fn raw(self) -> &'static Encoding {
        self.0
    }
}

/// Result of decoding file bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedText {
    /// Decoded text (line endings not yet normalized).
    pub text: String,
    /// Encoding used.
    pub encoding: TextEncoding,
    /// Whether a BOM was present (and therefore will be written back).
    pub bom: bool,
    /// Whether malformed sequences were replaced with U+FFFD while decoding.
    /// Callers must warn and must not silently save such text over the original.
    pub had_errors: bool,
}

/// Decodes `bytes`, either with a forced encoding or by detection.
#[must_use]
pub fn decode_bytes(bytes: &[u8], forced: Option<TextEncoding>) -> DecodedText {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let target = forced.map_or(encoding, TextEncoding::raw);
        if target == encoding {
            let (text, had_errors) = encoding.decode_without_bom_handling(&bytes[bom_len..]);
            return DecodedText {
                text: text.into_owned(),
                encoding: TextEncoding(encoding),
                bom: true,
                had_errors,
            };
        }
    }
    let encoding = match forced {
        Some(forced) => forced.raw(),
        None => detect(bytes),
    };
    let (text, had_errors) = encoding.decode_without_bom_handling(bytes);
    DecodedText {
        text: text.into_owned(),
        encoding: TextEncoding(encoding),
        bom: false,
        had_errors,
    }
}

fn detect(bytes: &[u8]) -> &'static Encoding {
    if std::str::from_utf8(bytes).is_ok() {
        return UTF_8;
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let guess = detector.guess(None, chardetng::Utf8Detection::Allow);
    // Insufficient confidence: a guess that cannot decode the bytes cleanly is
    // rejected and the bytes are treated as UTF-8.
    let (_, malformed) = guess.decode_without_bom_handling(bytes);
    if malformed { UTF_8 } else { guess }
}

/// A character could not be represented in the target encoding.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("character {character:?} at scalar offset {offset} cannot be encoded as {encoding}")]
pub struct EncodeError {
    /// Scalar offset of the first unencodable character in the input text.
    pub offset: usize,
    /// The character.
    pub character: char,
    /// Target encoding name.
    pub encoding: &'static str,
}

impl EncodeError {
    /// Stable error code.
    pub const CODE: &'static str = "text.unencodable";
}

/// Encodes `text` without any replacement; fails on the first unencodable scalar.
pub fn encode_text(text: &str, encoding: TextEncoding, bom: bool) -> Result<Vec<u8>, EncodeError> {
    let mut out = Vec::with_capacity(text.len() + 3);
    if bom {
        out.extend_from_slice(encoding.bom());
    }
    let raw = encoding.raw();
    if raw == UTF_8 {
        out.extend_from_slice(text.as_bytes());
    } else if raw == UTF_16LE {
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    } else if raw == UTF_16BE {
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_be_bytes());
        }
    } else {
        let mut encoder = raw.new_encoder();
        let capacity = encoder
            .max_buffer_length_from_utf8_without_replacement(text.len())
            .unwrap_or(text.len() * 4 + 16);
        let mut buffer = vec![0u8; capacity];
        let mut src = text;
        let mut consumed_total = 0usize;
        loop {
            let (result, read, written) =
                encoder.encode_from_utf8_without_replacement(src, &mut buffer, true);
            out.extend_from_slice(&buffer[..written]);
            consumed_total += read;
            match result {
                encoding_rs::EncoderResult::InputEmpty => break,
                encoding_rs::EncoderResult::OutputFull => {
                    src = &src[read..];
                }
                encoding_rs::EncoderResult::Unmappable(character) => {
                    let byte_end = consumed_total;
                    let offset = text[..byte_end].chars().count().saturating_sub(1);
                    return Err(EncodeError {
                        offset,
                        character,
                        encoding: raw.name(),
                    });
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_bom_is_detected_and_preserved() {
        let decoded = decode_bytes(b"\xEF\xBB\xBFhi", None);
        assert_eq!(decoded.text, "hi");
        assert!(decoded.bom);
        assert_eq!(decoded.encoding, TextEncoding::UTF8);
        assert_eq!(
            encode_text("hi", decoded.encoding, true).unwrap(),
            b"\xEF\xBB\xBFhi"
        );
    }

    #[test]
    fn utf16_round_trip() {
        let bytes = encode_text("中a", TextEncoding::UTF16LE, true).unwrap();
        assert_eq!(bytes, b"\xFF\xFE\x2D\x4E\x61\x00");
        let decoded = decode_bytes(&bytes, None);
        assert_eq!(decoded.text, "中a");
        assert_eq!(decoded.encoding, TextEncoding::UTF16LE);
    }

    #[test]
    fn gb18030_forced_round_trip() {
        // V36: a GB18030 file reopened as GB18030 decodes correctly and saves in place.
        let gb = TextEncoding::for_label("gb18030").unwrap();
        let bytes = encode_text("中文测试", gb, false).unwrap();
        let decoded = decode_bytes(&bytes, Some(gb));
        assert_eq!(decoded.text, "中文测试");
        assert!(!decoded.had_errors);
        assert_eq!(encode_text(&decoded.text, gb, false).unwrap(), bytes);
    }

    #[test]
    fn unencodable_character_is_an_error() {
        let latin = TextEncoding::for_label("windows-1252").unwrap();
        let err = encode_text("ab中c", latin, false).unwrap_err();
        assert_eq!(err.offset, 2);
        assert_eq!(err.character, '中');
    }

    #[test]
    fn detection_prefers_utf8_and_detects_legacy() {
        assert_eq!(
            decode_bytes("é".as_bytes(), None).encoding,
            TextEncoding::UTF8
        );
        let sjis = TextEncoding::for_label("shift_jis").unwrap();
        let bytes = encode_text(
            "これは日本語のテキストです。文字コードの判定を確認します。",
            sjis,
            false,
        )
        .unwrap();
        let decoded = decode_bytes(&bytes, None);
        assert_eq!(decoded.encoding, sjis);
        assert!(!decoded.had_errors);
    }
}
