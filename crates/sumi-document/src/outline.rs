//! Heading index, anchors, outline and statistics
//! (`docs/design/workspace.md#outline-table-contents-references-statistics`).

use crate::document::Document;
use std::collections::HashMap;
use std::ops::Range;
use sumi_syntax::{BlockKind, NodeId, visible_text};
use unicode_normalization::UnicodeNormalization;

/// One heading of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadingEntry {
    /// Node.
    pub node: NodeId,
    /// 1–6.
    pub level: u8,
    /// Visible text (formatting markup removed).
    pub text: String,
    /// Markup range of the heading block.
    pub range: Range<usize>,
    /// Export anchor (deduplicated).
    pub anchor: String,
}

/// Anchor slug: NFC → visible text → lowercase → keep letters/digits/space/`-`/`_`
/// → spaces to `-` → collapse `-` → trim `-` → `section` if empty.
#[must_use]
pub fn anchor_slug(visible: &str) -> String {
    let normalized: String = visible.nfc().collect();
    let mut out = String::new();
    for c in normalized.chars() {
        let c = if c.is_ascii() || c.is_alphabetic() {
            c.to_lowercase().next().unwrap_or(c)
        } else {
            c
        };
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else if c.is_whitespace() {
            out.push('-');
        }
    }
    let mut collapsed = String::with_capacity(out.len());
    for c in out.chars() {
        if c == '-' && collapsed.ends_with('-') {
            continue;
        }
        collapsed.push(c);
    }
    let trimmed = collapsed.trim_matches('-');
    if trimmed.is_empty() {
        "section".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// All headings in document order with deduplicated anchors.
#[must_use]
pub fn heading_index(doc: &Document) -> Vec<HeadingEntry> {
    let tree = doc.tree();
    let text = doc.text();
    let indexed = doc.indexed();
    let index = sumi_text::ScalarIndex::new(text);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for (i, b) in tree.blocks().iter().enumerate() {
        let BlockKind::Heading { level, .. } = b.kind else {
            continue;
        };
        let tokens = sumi_syntax::block_inlines(tree, i, text, &index, &doc.settings().parse);
        let visible = visible_text(&tokens, &|r| indexed.slice(r).to_owned());
        let base = anchor_slug(&visible);
        let anchor = match seen.get_mut(&base) {
            Some(n) => {
                *n += 1;
                format!("{base}-{n}")
            }
            None => {
                seen.insert(base.clone(), 0);
                base
            }
        };
        out.push(HeadingEntry {
            node: b.id,
            level,
            text: visible.trim().to_owned(),
            range: b.range.clone(),
            anchor,
        });
    }
    out
}

/// Resolves an in-document link target `#…` to a heading: exact anchor first,
/// then the URL-decoded anchor. Never fuzzy.
#[must_use]
pub fn resolve_anchor<'h>(headings: &'h [HeadingEntry], target: &str) -> Option<&'h HeadingEntry> {
    let t = target.strip_prefix('#').unwrap_or(target);
    headings.iter().find(|h| h.anchor == t).or_else(|| {
        let decoded = percent_decode(t);
        headings.iter().find(|h| h.anchor == decoded)
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An outline node: a heading with children mounted under the nearest
/// preceding heading of a smaller level (no invented headings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineNode {
    /// Index into the heading list.
    pub heading: usize,
    /// Children.
    pub children: Vec<OutlineNode>,
}

/// Builds the collapsible outline tree.
#[must_use]
pub fn outline_tree(headings: &[HeadingEntry]) -> Vec<OutlineNode> {
    fn build(headings: &[HeadingEntry], i: &mut usize, parent_level: u8) -> Vec<OutlineNode> {
        let mut out = Vec::new();
        while *i < headings.len() && headings[*i].level > parent_level {
            let me = *i;
            *i += 1;
            let children = build(headings, i, headings[me].level);
            out.push(OutlineNode {
                heading: me,
                children,
            });
        }
        out
    }
    let mut i = 0;
    let mut out = Vec::new();
    while i < headings.len() {
        out.extend(build(headings, &mut i, 0));
    }
    out
}

/// Case-insensitive contains filter keeping matches and their ancestors.
#[must_use]
pub fn filter_outline(
    headings: &[HeadingEntry],
    nodes: &[OutlineNode],
    query: &str,
) -> Vec<OutlineNode> {
    let q = query.to_lowercase();
    nodes
        .iter()
        .filter_map(|n| {
            let children = filter_outline(headings, &n.children, query);
            let hit = headings[n.heading].text.to_lowercase().contains(&q);
            (hit || !children.is_empty()).then(|| OutlineNode {
                heading: n.heading,
                children,
            })
        })
        .collect()
}

/// Word / character / line / reading-time statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Statistics {
    /// CJK characters count 1 each; runs of Latin letters/digits count 1.
    pub words: usize,
    /// Markdown source length in scalars.
    pub characters: usize,
    /// Line breaks + 1.
    pub lines: usize,
}

impl Statistics {
    /// Reading time in minutes, rounded; `None` means "≤ 1 minute".
    #[must_use]
    pub fn reading_minutes(&self, words_per_minute: u32) -> Option<u64> {
        let wpm = u64::from(words_per_minute.clamp(1, 999));
        let minutes = (self.words as u64 + wpm / 2) / wpm;
        (minutes > 1 || (minutes == 1 && self.words as u64 >= wpm)).then_some(minutes)
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

/// Statistics of `text`.
#[must_use]
pub fn count(text: &str) -> Statistics {
    let mut words = 0;
    let mut in_word = false;
    for c in text.chars() {
        if is_cjk(c) {
            words += 1;
            in_word = false;
        } else if c.is_alphanumeric() || c == '\'' && in_word {
            if !in_word {
                words += 1;
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }
    Statistics {
        words,
        characters: text.chars().count(),
        lines: text.matches('\n').count() + 1,
    }
}

/// Document statistics; `[TOC]` blocks do not contribute words (B08).
#[must_use]
pub fn document_statistics(doc: &Document) -> Statistics {
    let tree = doc.tree();
    let mut text = doc.text().to_owned();
    let tocs: Vec<Range<usize>> = tree
        .blocks()
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Toc))
        .map(|b| b.range.clone())
        .collect();
    let base = count(&text);
    if tocs.is_empty() {
        return base;
    }
    let indexed = doc.indexed();
    for r in tocs.iter().rev() {
        let (a, b) = (indexed.to_byte(r.start), indexed.to_byte(r.end));
        text.replace_range(a..b, "");
    }
    Statistics {
        words: count(&text).words,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors() {
        assert_eq!(anchor_slug("Hello, World!"), "hello-world");
        assert_eq!(anchor_slug("  --a  b--  "), "a-b");
        assert_eq!(anchor_slug("中文 标题"), "中文-标题");
        assert_eq!(anchor_slug("!!!"), "section");
        assert_eq!(anchor_slug("snake_case-x"), "snake_case-x");
    }

    #[test]
    fn statistics() {
        let s = count("Hello world 中文\nline2");
        assert_eq!(s.words, 5);
        assert_eq!(s.lines, 2);
        assert_eq!(s.characters, 20);
        assert_eq!(
            Statistics {
                words: 100,
                ..Default::default()
            }
            .reading_minutes(382),
            None
        );
        assert_eq!(
            Statistics {
                words: 764,
                ..Default::default()
            }
            .reading_minutes(382),
            Some(2)
        );
    }
}
