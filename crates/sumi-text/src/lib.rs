//! Text foundations for Sumi.
//!
//! All logical positions in Sumi are **Unicode scalar value offsets** into the
//! LF-normalized document text (see `docs/design/product.md#measurement-conventions`).
//! This crate provides the rope buffer that stores that text, the line-ending
//! bookkeeping that lets the original file style survive a round trip, encoding
//! detection and strict encoding, and extended-grapheme-cluster boundaries used for
//! cursor movement and deletion.

mod buffer;
mod encoding;
mod format;
mod grapheme;
mod indexed;
mod line_ending;

pub use buffer::{TextBuffer, TextRange};
pub use encoding::{DecodedText, EncodeError, TextEncoding, decode_bytes, encode_text};
pub use format::{FileFormat, LoadedText, SerializeError, load_text, serialize_text};
pub use grapheme::{
    is_grapheme_boundary, next_grapheme_boundary, next_word_boundary, prev_grapheme_boundary,
    prev_word_boundary, word_range_at,
};
pub use indexed::IndexedText;
pub use line_ending::{LineEnding, LineEndingMap};

/// Returns the number of Unicode scalar values in `text`.
#[must_use]
pub fn scalar_len(text: &str) -> usize {
    text.chars().count()
}

/// Converts a scalar offset into a byte offset within `text`.
///
/// Offsets past the end clamp to `text.len()`.
#[must_use]
pub fn scalar_to_byte(text: &str, scalar: usize) -> usize {
    text.char_indices()
        .nth(scalar)
        .map_or(text.len(), |(byte, _)| byte)
}

/// Converts a byte offset into a scalar offset within `text`.
///
/// A byte offset inside a multi-byte character maps to the start of that character.
#[must_use]
pub fn byte_to_scalar(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    let mut boundary = byte;
    while !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    text[..boundary].chars().count()
}

/// Incremental byte→scalar converter for monotonically increasing byte offsets.
///
/// Parsers that report byte ranges in ascending order use this to avoid
/// quadratic re-counting.
#[derive(Debug, Clone)]
pub struct ScalarIndex<'a> {
    text: &'a str,
    /// Byte offset of every 64th scalar, enabling O(1)-ish lookups in both directions.
    checkpoints: Vec<usize>,
}

impl<'a> ScalarIndex<'a> {
    const STRIDE: usize = 64;

    /// Builds an index over `text`.
    #[must_use]
    pub fn new(text: &'a str) -> Self {
        let mut checkpoints = Vec::with_capacity(text.len() / Self::STRIDE + 1);
        for (i, (byte, _)) in text.char_indices().enumerate() {
            if i % Self::STRIDE == 0 {
                checkpoints.push(byte);
            }
        }
        Self { text, checkpoints }
    }

    /// The indexed text.
    #[must_use]
    pub fn text(&self) -> &'a str {
        self.text
    }

    /// Converts a byte offset to a scalar offset.
    #[must_use]
    pub fn to_scalar(&self, byte: usize) -> usize {
        let byte = byte.min(self.text.len());
        let slot = match self.checkpoints.binary_search(&byte) {
            Ok(slot) => return slot * Self::STRIDE,
            Err(0) => return 0,
            Err(slot) => slot - 1,
        };
        let base_byte = self.checkpoints[slot];
        let mut end = byte;
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        slot * Self::STRIDE + self.text[base_byte..end].chars().count()
    }

    /// Converts a scalar offset to a byte offset.
    #[must_use]
    pub fn to_byte(&self, scalar: usize) -> usize {
        let slot = scalar / Self::STRIDE;
        let Some(&base) = self.checkpoints.get(slot) else {
            return self.text.len();
        };
        let rest = scalar % Self::STRIDE;
        self.text[base..]
            .char_indices()
            .nth(rest)
            .map_or(self.text.len(), |(b, _)| base + b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_index_round_trips_multibyte_text() {
        let text = "A😀é中".repeat(40);
        let index = ScalarIndex::new(&text);
        for (scalar, (byte, _)) in text.char_indices().enumerate() {
            assert_eq!(index.to_scalar(byte), scalar);
            assert_eq!(index.to_byte(scalar), byte);
        }
        assert_eq!(index.to_byte(scalar_len(&text)), text.len());
        assert_eq!(index.to_scalar(text.len()), scalar_len(&text));
    }

    #[test]
    fn free_conversions_clamp() {
        assert_eq!(scalar_to_byte("ab", 9), 2);
        assert_eq!(byte_to_scalar("é", 1), 0);
        assert_eq!(byte_to_scalar("é", 2), 1);
    }
}
