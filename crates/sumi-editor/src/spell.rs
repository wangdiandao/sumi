//! Spell checking of a document snapshot and the bookkeeping of its results
//! (`docs/design/settings.md#spell-checking-dictionaries`). Pure data, tested
//! headlessly; scheduling and drawing are in the editor entity.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::Arc;
use sumi_document::prose::{ProsePart, prose_blocks};
use sumi_document::{Document, DocumentId, TextEdit};
use sumi_spell::{
    CancelToken, Misspelling, SpellChecker, SpellDictionary, UserDictionary, WordSet,
};
use sumi_syntax::{ParseOptions, SyntaxTree};
use sumi_text::IndexedText;

/// What an editor checks spelling with. The application supplies it; `None`
/// turns spell checking off.
#[derive(Debug, Clone)]
pub struct SpellConfig {
    /// The dictionary of the document's language.
    pub dictionary: Arc<SpellDictionary>,
    /// Learned words.
    pub user: Arc<UserDictionary>,
    /// Words ignored until the application quits.
    pub ignored: Arc<WordSet>,
}

impl SpellConfig {
    /// A checker over this configuration.
    #[must_use]
    pub fn checker(&self) -> SpellChecker<'_> {
        SpellChecker::new(&self.dictionary, &self.user).ignoring(&self.ignored)
    }
}

/// A misspelled word in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellMark {
    /// The word as displayed.
    pub word: String,
    /// Its document parts (more than one when markup interrupts it).
    pub parts: Vec<ProsePart>,
}

impl SpellMark {
    /// Document range from the first to the last part.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        match (self.parts.first(), self.parts.last()) {
            (Some(a), Some(b)) => a.range.start..b.range.end,
            _ => 0..0,
        }
    }
}

/// Identity of a check; a result is used only while it still matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpellIdentity {
    pub document: DocumentId,
    pub epoch: u64,
    pub revision: u64,
    /// Counts configuration changes (language, learned and ignored words).
    pub generation: u64,
}

/// Results per block text, reused while the configuration stays the same.
pub(crate) type SpellCache = HashMap<(u64, usize), Arc<[Misspelling]>>;

/// A self-contained check that runs off the editing thread.
pub(crate) struct SpellJob {
    pub identity: SpellIdentity,
    pub text: IndexedText,
    pub tree: SyntaxTree,
    pub options: ParseOptions,
    pub config: SpellConfig,
    pub cache: SpellCache,
    pub cancel: CancelToken,
}

/// A finished check.
pub(crate) struct SpellOutput {
    pub identity: SpellIdentity,
    pub marks: Vec<SpellMark>,
    pub cache: SpellCache,
}

impl SpellJob {
    pub fn new(
        doc: &Document,
        generation: u64,
        config: SpellConfig,
        cache: SpellCache,
        cancel: CancelToken,
    ) -> Self {
        Self {
            identity: SpellIdentity {
                document: doc.id(),
                epoch: doc.epoch(),
                revision: doc.revision(),
                generation,
            },
            text: doc.indexed().clone(),
            tree: doc.tree().clone(),
            options: doc.settings().parse.clone(),
            config,
            cache,
            cancel,
        }
    }

    /// Checks every prose block; `None` once cancelled.
    pub fn run(self) -> Option<SpellOutput> {
        let checker = self.config.checker();
        let mut marks = Vec::new();
        let mut cache = SpellCache::new();
        for block in prose_blocks(&self.tree, &self.text, &self.options) {
            if self.cancel.is_cancelled() {
                return None;
            }
            let mut hasher = DefaultHasher::new();
            block.text.hash(&mut hasher);
            let key = (hasher.finish(), block.text.len());
            let found = cache
                .get(&key)
                .or_else(|| self.cache.get(&key))
                .cloned()
                .unwrap_or_else(|| checker.check(&block.text, &[]).into());
            marks.extend(found.iter().map(|m| SpellMark {
                word: m.word.clone(),
                parts: block.parts(&m.range),
            }));
            cache.insert(key, found);
        }
        Some(SpellOutput {
            identity: self.identity,
            marks,
            cache,
        })
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '_')
}

/// Moves `marks` through committed `edits` (sorted, pre-change coordinates)
/// so that underlines stay in place until the next check. A word that was
/// changed loses its mark.
pub(crate) fn map_marks(marks: &mut Vec<SpellMark>, edits: &[TextEdit]) {
    let mut next = 0;
    let mut delta: isize = 0;
    marks.retain_mut(|mark| {
        let word = mark.range();
        while let Some(e) = edits.get(next) {
            let apart = e.range.end < word.start
                || (e.range.end == word.start
                    && e.text.chars().next_back().is_some_and(|c| !is_word_char(c)));
            if !apart {
                break;
            }
            delta += e.text.chars().count() as isize - e.range.len() as isize;
            next += 1;
        }
        let touched = edits.get(next).is_some_and(|e| {
            e.range.start < word.end
                || (e.range.start == word.end && e.text.chars().next().is_none_or(is_word_char))
        });
        if touched {
            return false;
        }
        if delta != 0 {
            for p in &mut mark.parts {
                p.range = p.range.start.saturating_add_signed(delta)
                    ..p.range.end.saturating_add_signed(delta);
            }
        }
        true
    });
}

/// Edits replacing the word shown by `parts` with `replacement`. Characters
/// are distributed over the parts, so markup inside the word stays.
pub(crate) fn replacement_edits(parts: &[ProsePart], replacement: &str) -> Vec<TextEdit> {
    let mut rest = replacement.chars();
    let last = parts.len().saturating_sub(1);
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let text: String = if i == last {
                rest.by_ref().collect()
            } else {
                rest.by_ref().take(p.chars).collect()
            };
            TextEdit::new(p.range.clone(), text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::single_range_in_vec_init)]
    #![allow(clippy::unwrap_used)]

    use super::*;
    use pretty_assertions::assert_eq;
    use sumi_document::EditSettings;
    use sumi_spell::LanguageTag;
    use sumi_text::FileFormat;

    fn config() -> SpellConfig {
        let tag = LanguageTag::parse("en-US").unwrap();
        let aff = "SET UTF-8\n";
        let dic = "4\nhello\nworld\nword\nhere\n";
        SpellConfig {
            dictionary: Arc::new(SpellDictionary::from_hunspell(tag, aff, dic).unwrap()),
            user: Arc::new(UserDictionary::empty("unused")),
            ignored: Arc::default(),
        }
    }

    fn doc(text: &str) -> Document {
        Document::new(
            DocumentId(1),
            text,
            FileFormat::default(),
            EditSettings::default(),
        )
    }

    fn check(d: &Document) -> SpellOutput {
        SpellJob::new(d, 0, config(), SpellCache::new(), CancelToken::new())
            .run()
            .unwrap()
    }

    fn mark(start: usize, end: usize) -> SpellMark {
        SpellMark {
            word: "x".repeat(end - start),
            parts: vec![ProsePart {
                range: start..end,
                chars: end - start,
            }],
        }
    }

    fn mapped(marks: &[(usize, usize)], edits: &[TextEdit]) -> Vec<Range<usize>> {
        let mut m: Vec<_> = marks.iter().map(|&(a, b)| mark(a, b)).collect();
        map_marks(&mut m, edits);
        m.iter().map(SpellMark::range).collect()
    }

    #[test]
    fn marks_prose_in_document_offsets() {
        let d = doc("# 数 helo\n\n`wrod` hello **wr**od\n\n```\nwrod\n```\n");
        let out = check(&d);
        let words: Vec<_> = out.marks.iter().map(|m| m.word.as_str()).collect();
        assert_eq!(words, ["helo", "wrod"]);
        assert_eq!(d.indexed().slice(out.marks[0].range()), "helo");
        assert_eq!(d.indexed().slice(out.marks[1].range()), "wr**od");
    }

    #[test]
    fn a_cancelled_check_has_no_result() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let job = SpellJob::new(&doc("wrod"), 0, config(), SpellCache::new(), cancel);
        assert!(job.run().is_none());
    }

    #[test]
    fn unchanged_blocks_come_from_the_cache() {
        let d = doc("wrod\n\nhello");
        let mut cache = check(&d).cache;
        assert_eq!(cache.len(), 2);
        // A poisoned entry proves the cached value is used.
        for v in cache.values_mut() {
            *v = Arc::from([]);
        }
        let out = SpellJob::new(&d, 0, config(), cache, CancelToken::new())
            .run()
            .unwrap();
        assert!(out.marks.is_empty());
    }

    #[test]
    fn marks_follow_edits_around_them() {
        let marks = [(5, 9), (20, 24)];
        // Before, between and after.
        assert_eq!(
            mapped(&marks, &[TextEdit::insert(0, "ab")]),
            [7..11, 22..26]
        );
        assert_eq!(mapped(&marks, &[TextEdit::new(12..15, "")]), [5..9, 17..21]);
        assert_eq!(
            mapped(&marks, &[TextEdit::insert(30, "ab")]),
            [5..9, 20..24]
        );
        let two = [TextEdit::insert(0, "a"), TextEdit::insert(15, "b")];
        assert_eq!(mapped(&marks, &two), [6..10, 22..26]);
    }

    #[test]
    fn a_changed_word_loses_its_mark() {
        let marks = [(5, 9), (20, 24)];
        assert_eq!(mapped(&marks, &[TextEdit::insert(7, "x")]), vec![21..25]);
        // Typing at an edge extends the word unless it separates.
        assert_eq!(mapped(&marks, &[TextEdit::insert(9, "x")]), vec![21..25]);
        assert_eq!(mapped(&marks, &[TextEdit::insert(9, " ")]), [5..9, 21..25]);
        assert_eq!(mapped(&marks, &[TextEdit::insert(5, "x")]), vec![21..25]);
        assert_eq!(mapped(&marks, &[TextEdit::insert(5, " ")]), [6..10, 21..25]);
        // Removing the space before joins the words.
        assert_eq!(mapped(&marks, &[TextEdit::new(4..5, "")]), vec![19..23]);
        assert!(mapped(&marks, &[TextEdit::new(0..30, "")]).is_empty());
    }

    #[test]
    fn replacement_keeps_markup_inside_the_word() {
        let mut d = doc("**wr**od");
        let parts = check(&d).marks.remove(0).parts;
        let edits = replacement_edits(&parts, "words");
        let req = sumi_document::EditRequest {
            base_revision: d.revision(),
            edits,
            selection_after: sumi_document::Selection::caret(0),
            origin: sumi_document::Origin::Command,
            merge: None,
            replaces_document: false,
        };
        d.apply(req, 0).unwrap();
        assert_eq!(d.text(), "**wo**rds");
    }
}
