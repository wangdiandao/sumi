//! File-level text format: decode on open, serialize on save.

use crate::encoding::{DecodedText, EncodeError, TextEncoding, decode_bytes, encode_text};
use crate::line_ending::{LineEnding, LineEndingMap};

/// Output properties of a document file (`FileInfo` minus path and permissions).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileFormat {
    /// Encoding used to write the file.
    pub encoding: TextEncoding,
    /// Whether a BOM is written.
    pub bom: bool,
    /// Line-ending style and preserved exceptions.
    pub line_endings: LineEndingMap,
    /// Whether the file had a final newline when opened (informational: the
    /// newline itself lives in the text, so it round-trips unchanged).
    pub final_newline: bool,
}

impl FileFormat {
    /// Format for a brand new document: UTF-8 without BOM and the given line ending.
    #[must_use]
    pub fn new_document(line_ending: LineEnding) -> Self {
        Self {
            encoding: TextEncoding::UTF8,
            bom: false,
            line_endings: LineEndingMap::uniform(line_ending),
            final_newline: false,
        }
    }
}

/// Text and format obtained from file bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedText {
    /// LF-normalized text.
    pub text: String,
    /// Format needed to write it back.
    pub format: FileFormat,
    /// Whether decoding replaced malformed sequences (see [`DecodedText::had_errors`]).
    pub had_decode_errors: bool,
}

/// Decodes and LF-normalizes file bytes.
///
/// `fallback_line_ending` is used as the dominant style for files that contain
/// no line break at all.
#[must_use]
pub fn load_text(
    bytes: &[u8],
    forced: Option<TextEncoding>,
    fallback_line_ending: LineEnding,
) -> LoadedText {
    let DecodedText {
        text,
        encoding,
        bom,
        had_errors,
    } = decode_bytes(bytes, forced);
    let (text, line_endings) = LineEndingMap::normalize(&text, fallback_line_ending);
    let final_newline = text.ends_with('\n');
    LoadedText {
        text,
        format: FileFormat {
            encoding,
            bom,
            line_endings,
            final_newline,
        },
        had_decode_errors: had_errors,
    }
}

/// Serialization failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SerializeError {
    /// A character cannot be represented in the file encoding.
    #[error(transparent)]
    Unencodable(#[from] EncodeError),
}

impl SerializeError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unencodable(_) => EncodeError::CODE,
        }
    }
}

/// Produces file bytes for LF-normalized `text`.
///
/// When `insert_final_newline` is on ("Edit → Line Endings → Insert Final Newline
/// on Save"), a non-empty text that does not end with a newline gets exactly one;
/// existing trailing blank lines are never removed. An empty text always yields
/// zero bytes (`docs/design/document.md#final-newline`).
pub fn serialize_text(
    text: &str,
    format: &FileFormat,
    insert_final_newline: bool,
) -> Result<Vec<u8>, SerializeError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut owned;
    let mut body = text;
    if insert_final_newline && !text.ends_with('\n') {
        owned = String::with_capacity(text.len() + 1);
        owned.push_str(text);
        owned.push('\n');
        body = &owned;
    }
    let denormalized = format.line_endings.denormalize(body);
    owned = denormalized;
    Ok(encode_text(&owned, format.encoding, format.bom)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v29_unedited_crlf_file_round_trips_byte_for_byte() {
        let bytes = "# A\r\n\r\nB\r\n".as_bytes();
        let loaded = load_text(bytes, None, LineEnding::Lf);
        assert_eq!(loaded.text, "# A\n\nB\n");
        assert!(loaded.format.final_newline);
        assert_eq!(
            serialize_text(&loaded.text, &loaded.format, false).unwrap(),
            bytes
        );
    }

    #[test]
    fn v30_v31_final_newline() {
        let loaded = load_text(b"A", None, LineEnding::Lf);
        let edited = format!("{}B", loaded.text);
        assert_eq!(
            serialize_text(&edited, &loaded.format, false).unwrap(),
            b"AB"
        );
        assert_eq!(
            serialize_text(&edited, &loaded.format, true).unwrap(),
            b"AB\n"
        );
    }

    #[test]
    fn final_newline_keeps_extra_blank_lines_and_empty_is_zero_bytes() {
        let format = FileFormat::new_document(LineEnding::Lf);
        assert_eq!(serialize_text("A\n\n", &format, true).unwrap(), b"A\n\n");
        assert!(serialize_text("", &format, true).unwrap().is_empty());
    }

    #[test]
    fn d01_empty_document_saves_zero_bytes() {
        let format = FileFormat::new_document(LineEnding::Crlf);
        let bytes = serialize_text("", &format, false).unwrap();
        assert!(bytes.is_empty());
        let loaded = load_text(&bytes, None, LineEnding::Crlf);
        assert_eq!(loaded.text, "");
    }

    #[test]
    fn d03_bom_and_legacy_encodings_round_trip() {
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice("中文\r\n".as_bytes());
        let loaded = load_text(&bytes, None, LineEnding::Lf);
        assert!(loaded.format.bom);
        assert_eq!(
            serialize_text(&loaded.text, &loaded.format, false).unwrap(),
            bytes
        );

        let latin = TextEncoding::for_label("windows-1252").unwrap();
        let loaded = load_text(b"caf\xE9", Some(latin), LineEnding::Lf);
        assert_eq!(loaded.text, "café");
        let err = serialize_text("café 中", &loaded.format, false).unwrap_err();
        assert_eq!(err.code(), "text.unencodable");
    }
}
