//! Owned text with a scalar-offset index.

use std::ops::Range;

/// An owned `String` with an index for O(1)-ish scalar ↔ byte conversion.
///
/// Editing commands address text by Unicode scalar offsets; this type keeps
/// that cheap without storing `Vec<char>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexedText {
    text: String,
    /// Byte offset of every `STRIDE`-th scalar.
    checkpoints: Vec<usize>,
    len: usize,
}

const STRIDE: usize = 64;

impl IndexedText {
    /// Indexes `text`.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        let mut me = Self {
            text: text.into(),
            checkpoints: Vec::new(),
            len: 0,
        };
        me.reindex_from(0);
        me
    }

    fn reindex_from(&mut self, scalar: usize) {
        let slot = scalar / STRIDE;
        self.checkpoints.truncate(slot);
        let (start_byte, start_scalar) = match self.checkpoints.last() {
            Some(&b) => (b, (self.checkpoints.len() - 1) * STRIDE),
            None => (0, 0),
        };
        let mut count = start_scalar;
        for (b, _) in self.text[start_byte..].char_indices() {
            if count % STRIDE == 0 && count / STRIDE >= self.checkpoints.len() {
                self.checkpoints.push(start_byte + b);
            }
            count += 1;
        }
        self.len = count;
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Consumes into the inner string.
    #[must_use]
    pub fn into_string(self) -> String {
        self.text
    }

    /// Number of scalars.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Scalar → byte (clamped).
    #[must_use]
    pub fn to_byte(&self, scalar: usize) -> usize {
        if scalar >= self.len {
            return self.text.len();
        }
        let slot = scalar / STRIDE;
        let base = self.checkpoints[slot];
        let rest = scalar % STRIDE;
        self.text[base..]
            .char_indices()
            .nth(rest)
            .map_or(self.text.len(), |(b, _)| base + b)
    }

    /// Byte → scalar (a byte inside a character maps to that character).
    #[must_use]
    pub fn to_scalar(&self, byte: usize) -> usize {
        let byte = byte.min(self.text.len());
        let slot = match self.checkpoints.binary_search(&byte) {
            Ok(slot) => return slot * STRIDE,
            Err(0) => return 0,
            Err(slot) => slot - 1,
        };
        let base = self.checkpoints[slot];
        let mut end = byte;
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        slot * STRIDE + self.text[base..end].chars().count()
    }

    /// Text in a scalar range (clamped).
    #[must_use]
    pub fn slice(&self, range: Range<usize>) -> &str {
        let end = range.end.min(self.len);
        let start = range.start.min(end);
        &self.text[self.to_byte(start)..self.to_byte(end)]
    }

    /// Scalar at `offset`.
    #[must_use]
    pub fn char_at(&self, offset: usize) -> Option<char> {
        if offset >= self.len {
            return None;
        }
        self.text[self.to_byte(offset)..].chars().next()
    }

    /// Scalar before `offset`.
    #[must_use]
    pub fn char_before(&self, offset: usize) -> Option<char> {
        if offset == 0 {
            return None;
        }
        self.char_at(offset - 1)
    }

    /// Replaces a scalar range; returns the inserted range.
    pub fn replace(&mut self, range: Range<usize>, with: &str) -> Range<usize> {
        let end = range.end.min(self.len);
        let start = range.start.min(end);
        let (bs, be) = (self.to_byte(start), self.to_byte(end));
        self.text.replace_range(bs..be, with);
        self.reindex_from(start);
        start..start + with.chars().count()
    }

    /// Start of the line containing `offset`.
    #[must_use]
    pub fn line_start(&self, offset: usize) -> usize {
        let b = self.to_byte(offset);
        self.text[..b]
            .rfind('\n')
            .map_or(0, |i| self.to_scalar(i + 1))
    }

    /// End of the line containing `offset` (position of its LF or text end).
    #[must_use]
    pub fn line_end(&self, offset: usize) -> usize {
        let b = self.to_byte(offset);
        self.text[b..]
            .find('\n')
            .map_or(self.len, |i| self.to_scalar(b + i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_and_index() {
        let mut t = IndexedText::new("a😀é\nx".repeat(50));
        assert_eq!(t.len(), 250);
        assert_eq!(t.slice(1..3), "😀é");
        t.replace(1..2, "中文");
        assert_eq!(t.slice(0..4), "a中文é");
        assert_eq!(t.len(), 251);
        for s in 0..=t.len() {
            assert_eq!(t.to_scalar(t.to_byte(s)), s);
        }
        assert_eq!(t.line_start(6), 5);
        assert_eq!(t.line_end(0), 4);
        assert_eq!(t.char_before(1), Some('a'));
    }
}
