//! Checking text (`docs/design/settings.md#spell-checking-dictionaries`).
//!
//! Only natural-language body text is checked, never code, math, URLs or
//! HTML tags. The editor knows the Markdown structure (from `sumi-syntax`,
//! which this crate does not depend on), so it passes the ranges to skip:
//! code spans and blocks, math, raw HTML, front matter, link destinations,
//! autolinks, and anything else that is not prose. This module additionally
//! skips runs that look like bare URLs or e-mail addresses, and tokens that
//! are not plain words.
//!
//! All positions are Unicode scalar value offsets into the given text
//! (`docs/development.md#coding-conventions`).

use crate::dictionary::SpellDictionary;
use crate::user_dict::{UserDictionary, WordSet};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// A misspelled word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misspelling {
    /// Scalar-value range of the word in the checked text.
    pub range: Range<usize>,
    /// The word as written.
    pub word: String,
}

/// The spelling part of the editing-area context menu
/// (`docs/design/settings.md#context-menus`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpellingActions {
    /// Replacement suggestions, best first (only for misspelled words).
    pub suggestions: Vec<String>,
    /// Offer "Learn Spelling" (the word is misspelled).
    pub learn: bool,
    /// Offer "Unlearn Spelling" (the word is in the user dictionary).
    pub unlearn: bool,
}

/// Checks text against one dictionary plus the user dictionary and the words
/// ignored in this session.
#[derive(Debug, Clone, Copy)]
pub struct SpellChecker<'a> {
    dictionary: &'a SpellDictionary,
    user: &'a UserDictionary,
    ignored: Option<&'a WordSet>,
}

impl<'a> SpellChecker<'a> {
    /// A checker for `dictionary` that also accepts learned words.
    #[must_use]
    pub const fn new(dictionary: &'a SpellDictionary, user: &'a UserDictionary) -> Self {
        Self {
            dictionary,
            user,
            ignored: None,
        }
    }

    /// Also accepts the words in `ignored` ("Ignore Spelling").
    #[must_use]
    pub const fn ignoring(mut self, ignored: &'a WordSet) -> Self {
        self.ignored = Some(ignored);
        self
    }

    /// Whether a single word is spelled correctly.
    #[must_use]
    pub fn is_correct(&self, word: &str) -> bool {
        self.user.accepts(word)
            || self.ignored.is_some_and(|w| w.accepts(word))
            || self.dictionary.check(word)
    }

    /// Misspelled words of `text`, in order, ignoring the scalar-value ranges
    /// in `skip` (any order, may overlap or exceed the text).
    #[must_use]
    pub fn check(&self, text: &str, skip: &[Range<usize>]) -> Vec<Misspelling> {
        let english = self.dictionary.tag().is_english();
        let index = CharIndex::new(text);
        words(text, &index, skip, english)
            .filter_map(|range| {
                let word = &text[index.byte(range.start)..index.byte(range.end)];
                (!self.is_correct(word)).then(|| Misspelling {
                    range,
                    word: word.to_owned(),
                })
            })
            .collect()
    }

    /// Replacement suggestions for `word`, best first.
    #[must_use]
    pub fn suggestions(&self, word: &str) -> Vec<String> {
        self.dictionary.suggest(word)
    }

    /// Context-menu entries for the word under the pointer.
    #[must_use]
    pub fn actions(&self, word: &str) -> SpellingActions {
        if self.user.contains(word) {
            return SpellingActions {
                unlearn: true,
                ..SpellingActions::default()
            };
        }
        if self.is_correct(word) {
            return SpellingActions::default();
        }
        SpellingActions {
            suggestions: self.suggestions(word),
            learn: true,
            unlearn: false,
        }
    }
}

/// The checkable word containing scalar offset `offset` (a caret at either
/// edge of a word counts), using the same rules as [`SpellChecker::check`].
#[must_use]
pub fn word_at(
    text: &str,
    offset: usize,
    skip: &[Range<usize>],
    english: bool,
) -> Option<(Range<usize>, String)> {
    let index = CharIndex::new(text);
    words(text, &index, skip, english)
        .find(|r| r.start <= offset && offset <= r.end)
        .map(|r| {
            let word = text[index.byte(r.start)..index.byte(r.end)].to_owned();
            (r, word)
        })
}

/// Byte offset of every scalar value, plus the text length.
struct CharIndex {
    bytes: Vec<usize>,
}

impl CharIndex {
    fn new(text: &str) -> Self {
        let mut bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
        bytes.push(text.len());
        Self { bytes }
    }

    fn len(&self) -> usize {
        self.bytes.len() - 1
    }

    fn byte(&self, char_offset: usize) -> usize {
        self.bytes[char_offset.min(self.len())]
    }

    fn char(&self, byte_offset: usize) -> usize {
        self.bytes.partition_point(|&b| b < byte_offset)
    }
}

/// Sorted, merged, clamped ranges.
fn normalize(mut ranges: Vec<Range<usize>>, len: usize) -> Vec<Range<usize>> {
    for r in &mut ranges {
        r.end = r.end.min(len);
        r.start = r.start.min(r.end);
    }
    ranges.retain(|r| !r.is_empty());
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Whitespace-delimited runs that look like a URL or e-mail address.
fn url_ranges(text: &str, index: &CharIndex) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = None;
    let mut push = |s: usize, e: usize| {
        if looks_like_url(&text[s..e]) {
            out.push(index.char(s)..index.char(e));
        }
    };
    for (b, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (true, Some(s)) => {
                push(s, b);
                start = None;
            }
            (false, None) => start = Some(b),
            _ => {}
        }
    }
    if let Some(s) = start {
        push(s, text.len());
    }
    out
}

fn looks_like_url(chunk: &str) -> bool {
    let lower = chunk
        .trim_start_matches(['(', '<', '[', '"', '\'', '\u{201c}', '\u{2018}'])
        .to_lowercase();
    if lower.contains("://") || lower.starts_with("www.") || lower.starts_with("mailto:") {
        return true;
    }
    lower.split_once('@').is_some_and(|(user, host)| {
        !user.is_empty()
            && host
                .split_once('.')
                .is_some_and(|(a, b)| !a.is_empty() && b.chars().any(char::is_alphanumeric))
    })
}

/// Scripts written without spaces between words, which a Hunspell
/// dictionary cannot segment.
fn is_unsegmented_script(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0EFF}'     // Thai, Lao
        | '\u{1000}'..='\u{109F}'   // Myanmar
        | '\u{1780}'..='\u{17FF}'   // Khmer
        | '\u{3040}'..='\u{30FF}'   // Hiragana, Katakana
        | '\u{31F0}'..='\u{31FF}'   // Katakana extensions
        | '\u{3400}'..='\u{4DBF}'   // CJK extension A
        | '\u{4E00}'..='\u{9FFF}'   // CJK unified ideographs
        | '\u{F900}'..='\u{FAFF}'   // CJK compatibility ideographs
        | '\u{FF66}'..='\u{FF9F}'   // Half-width Katakana
        | '\u{20000}'..='\u{3FFFF}' // CJK extensions B and later
    )
}

fn is_latin_letter(c: char) -> bool {
    c.is_ascii_alphabetic()
        || (c.is_alphabetic() && matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}'))
}

/// Whether a segmented token is a word to check.
///
/// Skipped: tokens with digits (`2nd`, `v1`), `_` (identifiers) or an
/// internal `.` (abbreviations, file and host names); tokens in scripts
/// without word spacing; and, for English dictionaries, tokens with no Latin
/// letter (other scripts are "checked as English" without being flagged).
fn is_checkable(word: &str, english: bool) -> bool {
    if !word.chars().any(char::is_alphabetic) {
        return false;
    }
    if word
        .chars()
        .any(|c| c.is_numeric() || c == '_' || c == '.' || is_unsegmented_script(c))
    {
        return false;
    }
    !english || word.chars().any(is_latin_letter)
}

/// Scalar ranges of the checkable words of `text`.
fn words<'t>(
    text: &'t str,
    index: &'t CharIndex,
    skip: &[Range<usize>],
    english: bool,
) -> impl Iterator<Item = Range<usize>> + 't {
    let mut skipped = skip.to_vec();
    skipped.extend(url_ranges(text, index));
    let skipped = normalize(skipped, index.len());
    let mut segments = Vec::with_capacity(skipped.len() + 1);
    let mut pos = 0;
    for r in &skipped {
        if pos < r.start {
            segments.push(pos..r.start);
        }
        pos = r.end;
    }
    if pos < index.len() {
        segments.push(pos..index.len());
    }
    segments.into_iter().flat_map(move |seg| {
        let base = index.byte(seg.start);
        let slice = &text[base..index.byte(seg.end)];
        slice
            .unicode_word_indices()
            .filter(move |(_, w)| is_checkable(w, english))
            .map(move |(b, w)| index.char(base + b)..index.char(base + b + w.len()))
    })
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)] // skip lists with one range
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn tokens(text: &str, skip: &[Range<usize>], english: bool) -> Vec<String> {
        let index = CharIndex::new(text);
        words(text, &index, skip, english)
            .map(|r| text.chars().skip(r.start).take(r.len()).collect())
            .collect()
    }

    #[test]
    fn splits_words_with_apostrophes() {
        assert_eq!(
            tokens("Don't stop, it\u{2019}s fine.", &[], true),
            ["Don't", "stop", "it\u{2019}s", "fine"]
        );
    }

    #[test]
    fn skips_caller_ranges_in_scalar_offsets() {
        // "数" is one scalar; the skip range covers "`codez`".
        let text = "数 wrod `codez` here";
        let start = text.chars().position(|c| c == '`').unwrap();
        let skip = [start..start + 7];
        assert_eq!(tokens(text, &skip, true), ["wrod", "here"]);
    }

    #[test]
    fn skip_ranges_may_overlap_and_exceed_text() {
        let text = "one two three";
        assert_eq!(tokens(text, &[8..100, 0..2, 1..4], true), ["two"]);
        assert_eq!(tokens(text, &[3..3, 7..7], true), ["one", "two", "three"]);
    }

    #[test]
    fn skips_bare_urls_and_emails() {
        let text =
            "see https://exmaple.com/pathh and (www.foo.org) or mailto:x@y.z mail me@exmple.org ok";
        assert_eq!(tokens(text, &[], true), ["see", "and", "or", "mail", "ok"]);
    }

    #[test]
    fn skips_non_words() {
        let text = "2nd v1 snake_case e.g file.txt -- 42";
        assert!(tokens(text, &[], true).is_empty());
    }

    #[test]
    fn skips_unspaced_scripts_and_non_latin_under_english() {
        assert_eq!(tokens("中文wrod 日本語 ไทย", &[], true), ["wrod"]);
        assert_eq!(tokens("नमस्ते Привет word", &[], true), ["word"]);
        assert_eq!(tokens("Привет мир", &[], false), ["Привет", "мир"]);
    }

    #[test]
    fn url_detection() {
        assert!(looks_like_url("<http://a>"));
        assert!(looks_like_url("WWW.Example.com"));
        assert!(looks_like_url("a@b.c"));
        assert!(!looks_like_url("@handle"));
        assert!(!looks_like_url("x@y"));
        assert!(!looks_like_url("plain"));
    }

    #[test]
    fn char_index_round_trip() {
        let text = "a漢😀b";
        let index = CharIndex::new(text);
        assert_eq!(index.len(), 4);
        assert_eq!(index.byte(3), text.len() - 1);
        assert_eq!(index.char(text.len() - 1), 3);
        assert_eq!(index.byte(99), text.len());
    }
}
