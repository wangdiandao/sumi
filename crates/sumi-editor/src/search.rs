//! The text that document find searches
//! (`docs/design/workspace.md#document-find`).
//!
//! In Live Preview the scope is the visible semantic text: every leaf
//! (paragraphs, headings, table cells, code) as displayed with all markup
//! collapsed, joined by line breaks, so hidden delimiters never match and
//! nothing is searched twice. In Source Code Mode the scope is the complete
//! markup text. Either way matches map back to document scalar ranges, which
//! is what selection, highlighting and replacement use.

use crate::model::ViewModel;
use crate::projection::LeafProjection;
use std::ops::Range;
use sumi_document::Document;

/// What a find query searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    /// Visible semantic text (Live Preview).
    Visible,
    /// Complete markup text (Source Code Mode).
    Markup,
}

#[derive(Debug, Clone)]
struct Segment {
    /// Byte range of the leaf in [`SearchCorpus::text`].
    bytes: Range<usize>,
    projection: LeafProjection,
}

/// A searchable snapshot of a document. It owns its data, so searching can
/// run off the editing thread.
#[derive(Debug, Clone)]
pub struct SearchCorpus {
    scope: SearchScope,
    /// Document revision the corpus was taken from.
    revision: u64,
    text: String,
    segments: Vec<Segment>,
}

impl SearchCorpus {
    /// Snapshot of `doc` for `scope`.
    #[must_use]
    pub fn new(doc: &Document, scope: SearchScope) -> Self {
        let revision = doc.revision();
        if scope == SearchScope::Markup {
            return Self {
                scope,
                revision,
                text: doc.text().to_owned(),
                segments: Vec::new(),
            };
        }
        let model = ViewModel::build(doc, None, 0, None);
        let mut text = String::new();
        let mut segments = Vec::new();
        for key in &model.order {
            let projection = &model.leaves[key].projection;
            if projection.text.is_empty() && projection.doc_range.is_empty() {
                continue;
            }
            if !segments.is_empty() {
                text.push('\n');
            }
            let start = text.len();
            text.push_str(&projection.text);
            segments.push(Segment {
                bytes: start..text.len(),
                projection: projection.clone(),
            });
        }
        Self {
            scope,
            revision,
            text,
            segments,
        }
    }

    /// The scope searched.
    #[must_use]
    pub fn scope(&self) -> SearchScope {
        self.scope
    }

    /// Document revision of the snapshot.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The searchable text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Maps sorted scalar ranges of [`Self::text`] to document scalar
    /// ranges, in one pass.
    #[must_use]
    pub fn to_doc(&self, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
        if self.scope == SearchScope::Markup {
            return ranges.to_vec();
        }
        let mut cursor = Cursor::new(&self.text);
        ranges
            .iter()
            .map(|r| {
                let s = cursor.byte(r.start);
                let start = self.point(s, false);
                let e = cursor.byte(r.end);
                let end = self.point(e, true);
                start..end.max(start)
            })
            .collect()
    }

    /// Document position of a corpus byte. Bytes on a joining line break map
    /// to the end of the previous leaf (`end`) or the start of the next one.
    fn point(&self, byte: usize, end: bool) -> usize {
        let ix = self.segments.partition_point(|s| s.bytes.end < byte);
        let Some(seg) = self.segments.get(ix) else {
            return self
                .segments
                .last()
                .map_or(0, |s| s.projection.doc_range.end);
        };
        if byte < seg.bytes.start {
            // On the separator before `seg`.
            return if end && ix > 0 {
                self.segments[ix - 1].projection.doc_range.end
            } else {
                seg.projection.doc_range.start
            };
        }
        let local = byte - seg.bytes.start;
        if end {
            seg.projection.to_doc_end(local)
        } else {
            seg.projection.to_doc(local)
        }
    }
}

/// Forward-only scalar → byte conversion for sorted queries.
struct Cursor<'a> {
    text: &'a str,
    byte: usize,
    scalar: usize,
}

impl<'a> Cursor<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            scalar: 0,
        }
    }

    fn byte(&mut self, scalar: usize) -> usize {
        if scalar < self.scalar {
            self.byte = 0;
            self.scalar = 0;
        }
        while self.scalar < scalar {
            let Some(c) = self.text[self.byte..].chars().next() else {
                break;
            };
            self.byte += c.len_utf8();
            self.scalar += 1;
        }
        self.byte
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use sumi_document::find::{FindQuery, find_in};
    use sumi_document::{DocumentId, EditSettings};
    use sumi_text::FileFormat;

    fn doc(text: &str) -> Document {
        Document::new(
            DocumentId(1),
            text,
            FileFormat::default(),
            EditSettings::default(),
        )
    }

    fn search(d: &Document, scope: SearchScope, pattern: &str) -> Vec<Range<usize>> {
        let corpus = SearchCorpus::new(d, scope);
        let q = FindQuery {
            pattern: pattern.to_owned(),
            ..FindQuery::default()
        };
        let (hits, _) = find_in(corpus.text(), &q).unwrap();
        corpus.to_doc(&hits)
    }

    #[test]
    fn visible_scope_skips_hidden_markup() {
        let d = doc("# Title\n\nSome **bold** text and `code`.\n");
        assert!(search(&d, SearchScope::Visible, "**").is_empty());
        assert!(search(&d, SearchScope::Visible, "#").is_empty());
        // "bold text" spans a collapsed delimiter.
        let hits = search(&d, SearchScope::Visible, "bold text");
        assert_eq!(hits.len(), 1);
        assert_eq!(&d.text()[hits[0].clone()], "bold** text");
        let whole = search(&d, SearchScope::Visible, "bold");
        assert_eq!(&d.text()[whole[0].clone()], "bold", "hidden `**` stay out");
        assert_eq!(search(&d, SearchScope::Markup, "**").len(), 2);
    }

    #[test]
    fn code_blocks_are_searched_once() {
        let d = doc("Para\n\n```rust\nlet x = 1;\n```\n");
        let hits = search(&d, SearchScope::Visible, "let x");
        assert_eq!(hits.len(), 1);
        assert_eq!(&d.text()[hits[0].clone()], "let x");
    }

    #[test]
    fn matches_map_across_non_ascii_leaves() {
        let d = doc("第一段 é\n\n第二段 é\n");
        let hits = search(&d, SearchScope::Visible, "é");
        let chars: Vec<char> = d.text().chars().collect();
        assert_eq!(hits.len(), 2);
        for h in hits {
            let s: String = chars[h].iter().collect();
            assert_eq!(s, "é");
        }
    }
}
