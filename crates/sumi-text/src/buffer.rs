//! Rope-backed authoritative text buffer addressed by scalar offsets.

use ropey::Rope;
use std::ops::Range;

/// Half-open range of Unicode scalar offsets.
pub type TextRange = Range<usize>;

/// The authoritative, LF-normalized document text.
///
/// The buffer never contains `\r`; callers normalize line endings on load and
/// insertion (see [`crate::LineEndingMap`]). All positions are scalar offsets; byte
/// offsets never leak out of this type except through the explicit conversions.
#[derive(Debug, Clone, Default)]
pub struct TextBuffer {
    rope: Rope,
}

impl TextBuffer {
    /// Creates an empty buffer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a buffer from LF-normalized text.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    /// Number of Unicode scalars.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    /// Whether the buffer is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rope.len() == 0
    }

    /// Number of UTF-8 bytes.
    #[must_use]
    pub fn len_bytes(&self) -> usize {
        self.rope.len()
    }

    fn byte(&self, scalar: usize) -> usize {
        self.rope.char_to_byte_idx(scalar.min(self.len()))
    }

    /// Returns the text in `range` (clamped to the buffer).
    #[must_use]
    pub fn slice(&self, range: TextRange) -> String {
        let end = range.end.min(self.len());
        let start = range.start.min(end);
        self.rope
            .slice(self.byte(start)..self.byte(end))
            .to_string()
    }

    /// Returns the scalar at `offset`, if any.
    #[must_use]
    pub fn char_at(&self, offset: usize) -> Option<char> {
        if offset >= self.len() {
            return None;
        }
        Some(self.rope.char(self.byte(offset)))
    }

    /// Replaces `range` with `text` and returns the range of the inserted text.
    ///
    /// The range is clamped to the buffer. `text` must already be LF-normalized.
    pub fn replace(&mut self, range: TextRange, text: &str) -> TextRange {
        let end = range.end.min(self.len());
        let start = range.start.min(end);
        let (bs, be) = (self.byte(start), self.byte(end));
        if be > bs {
            self.rope.remove(bs..be);
        }
        if !text.is_empty() {
            self.rope.insert(bs, text);
        }
        start..start + text.chars().count()
    }

    /// Full text as an owned string.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.rope.to_string()
    }

    /// Converts a scalar offset to a UTF-8 byte offset (for UI layers that need bytes).
    #[must_use]
    pub fn scalar_to_byte(&self, scalar: usize) -> usize {
        self.byte(scalar)
    }

    /// Converts a UTF-8 byte offset to a scalar offset.
    #[must_use]
    pub fn byte_to_scalar(&self, byte: usize) -> usize {
        self.rope.byte_to_char_idx(byte.min(self.rope.len()))
    }
}

impl PartialEq for TextBuffer {
    fn eq(&self, other: &Self) -> bool {
        self.rope == other.rope
    }
}

impl Eq for TextBuffer {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_uses_scalar_offsets() {
        let mut buf = TextBuffer::from_text("A😀e\u{301}中");
        assert_eq!(buf.len(), 5);
        let inserted = buf.replace(1..2, "xy");
        assert_eq!(inserted, 1..3);
        assert_eq!(buf.to_text(), "Axye\u{301}中");
        assert_eq!(buf.slice(3..6), "e\u{301}中");
        assert_eq!(buf.char_at(5), Some('中'));
        assert_eq!(buf.char_at(6), None);
    }

    #[test]
    fn replace_clamps_out_of_range() {
        let mut buf = TextBuffer::from_text("ab");
        buf.replace(5..9, "c");
        assert_eq!(buf.to_text(), "abc");
    }
}
