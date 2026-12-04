//! Extended grapheme cluster and word boundaries in scalar offsets.
//!
//! Cursor movement and deletion move by extended grapheme clusters; positions
//! are always scalar offsets (`docs/design/product.md#measurement-conventions`).

use unicode_segmentation::UnicodeSegmentation;

fn scalar_boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut scalar = 0usize;
    let mut last_byte = 0usize;
    text.grapheme_indices(true)
        .map(move |(byte, _)| {
            scalar += text[last_byte..byte].chars().count();
            last_byte = byte;
            scalar
        })
        .chain(std::iter::once(text.chars().count()))
}

/// Whether `offset` is on an extended grapheme cluster boundary of `text`.
#[must_use]
pub fn is_grapheme_boundary(text: &str, offset: usize) -> bool {
    scalar_boundaries(text).any(|b| b == offset)
}

/// The next grapheme boundary strictly after `offset` (or the end of `text`).
#[must_use]
pub fn next_grapheme_boundary(text: &str, offset: usize) -> usize {
    scalar_boundaries(text)
        .find(|&b| b > offset)
        .unwrap_or_else(|| text.chars().count())
}

/// The previous grapheme boundary strictly before `offset` (or 0).
#[must_use]
pub fn prev_grapheme_boundary(text: &str, offset: usize) -> usize {
    scalar_boundaries(text)
        .take_while(|&b| b < offset)
        .last()
        .unwrap_or(0)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\u{200d}'
}

fn word_segments(text: &str) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let mut scalar = 0usize;
    for segment in text.split_word_bounds() {
        let len = segment.chars().count();
        let wordy = segment.chars().any(is_word_char);
        out.push((scalar, scalar + len, wordy));
        scalar += len;
    }
    out
}

/// The word range containing `offset` (UAX #29 word boundaries).
///
/// When `offset` sits between a word and a non-word segment the word wins; on
/// whitespace/punctuation the single segment is returned.
#[must_use]
pub fn word_range_at(text: &str, offset: usize) -> std::ops::Range<usize> {
    let segments = word_segments(text);
    let mut fallback = None;
    for &(start, end, wordy) in &segments {
        if start <= offset && offset <= end && wordy {
            return start..end;
        }
        if start <= offset && offset < end && fallback.is_none() {
            fallback = Some(start..end);
        }
    }
    fallback.unwrap_or(offset..offset)
}

/// Start of the next word end after `offset` (Ctrl+Right semantics).
#[must_use]
pub fn next_word_boundary(text: &str, offset: usize) -> usize {
    word_segments(text)
        .into_iter()
        .find(|&(_, end, wordy)| wordy && end > offset)
        .map_or_else(|| text.chars().count(), |(_, end, _)| end)
}

/// Start of the previous word before `offset` (Ctrl+Left semantics).
#[must_use]
pub fn prev_word_boundary(text: &str, offset: usize) -> usize {
    word_segments(text)
        .into_iter()
        .filter(|&(start, _, wordy)| wordy && start < offset)
        .last()
        .map_or(0, |(start, _, _)| start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_and_combining_marks_are_single_clusters() {
        // D07 / V15 / V16
        let text = "A😀e\u{301}中";
        assert_eq!(prev_grapheme_boundary(text, 2), 1);
        assert_eq!(next_grapheme_boundary(text, 1), 2);
        assert_eq!(next_grapheme_boundary(text, 2), 4);
        assert_eq!(prev_grapheme_boundary(text, 4), 2);
        assert!(!is_grapheme_boundary(text, 3));
        assert_eq!(next_grapheme_boundary(text, 5), 5);
    }

    #[test]
    fn zwj_family_is_one_cluster() {
        let text = "👨\u{200d}👩\u{200d}👧x";
        assert_eq!(next_grapheme_boundary(text, 0), 5);
    }

    #[test]
    fn words() {
        let text = "hello, wörld foo_bar";
        assert_eq!(word_range_at(text, 2), 0..5);
        assert_eq!(word_range_at(text, 9), 7..12);
        assert_eq!(word_range_at(text, 15), 13..20);
        assert_eq!(next_word_boundary(text, 0), 5);
        assert_eq!(prev_word_boundary(text, 12), 7);
    }
}
