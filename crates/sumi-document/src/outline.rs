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
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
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

/// One visible row of the collapsible outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutlineRow {
    /// Index into the heading list.
    pub heading: usize,
    /// Nesting depth in the tree (0 for a root).
    pub depth: usize,
    /// Whether the heading has sub-headings.
    pub has_children: bool,
    /// Whether its sub-headings are shown.
    pub expanded: bool,
}

/// The visible rows of the collapsible outline: the children of a heading
/// for which `collapsed` holds are left out.
#[must_use]
pub fn outline_rows(
    nodes: &[OutlineNode],
    collapsed: &dyn Fn(usize) -> bool,
) -> Vec<OutlineRow> {
    fn push(
        nodes: &[OutlineNode],
        depth: usize,
        collapsed: &dyn Fn(usize) -> bool,
        out: &mut Vec<OutlineRow>,
    ) {
        for n in nodes {
            let has_children = !n.children.is_empty();
            let expanded = has_children && !collapsed(n.heading);
            out.push(OutlineRow {
                heading: n.heading,
                depth,
                has_children,
                expanded,
            });
            if expanded {
                push(&n.children, depth + 1, collapsed, out);
            }
        }
    }
    let mut out = Vec::new();
    push(nodes, 0, collapsed, &mut out);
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
            (hit || !children.is_empty()).then_some(OutlineNode {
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

/// Document statistics. `[TOC]` blocks (B08) and the YAML front matter,
/// which is metadata, do not contribute words
/// (`docs/design/workspace.md#word-character-statistics`).
#[must_use]
pub fn document_statistics(doc: &Document) -> Statistics {
    let tree = doc.tree();
    let mut text = doc.text().to_owned();
    let excluded: Vec<Range<usize>> = tree
        .blocks()
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Toc | BlockKind::FrontMatter))
        .map(|b| b.range.clone())
        .collect();
    let base = count(&text);
    if excluded.is_empty() {
        return base;
    }
    let indexed = doc.indexed();
    for r in excluded.iter().rev() {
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
    fn front_matter_and_toc_add_no_words() {
        let doc = |text: &str| {
            Document::new(
                crate::DocumentId(1),
                text,
                sumi_text::FileFormat::default(),
                crate::EditSettings::default(),
            )
        };
        let text = "---\ntitle: A long title\nauthor: Someone\n---\n\nTwo words\n";
        let s = document_statistics(&doc(text));
        assert_eq!(s.words, 2);
        // Characters and lines still describe the whole source text.
        assert_eq!(s.characters, text.chars().count());
        assert_eq!(s.lines, 7);
        assert_eq!(document_statistics(&doc("[TOC]\n\nOne\n")).words, 1);
    }

    #[test]
    fn collapsed_headings_hide_their_children() {
        let h = |level| HeadingEntry {
            node: NodeId(0),
            level,
            text: String::new(),
            range: 0..0,
            anchor: String::new(),
        };
        // A level jump (1 -> 3) invents no heading.
        let headings = [h(1), h(3), h(2), h(1)];
        let tree = outline_tree(&headings);
        let all = outline_rows(&tree, &|_| false);
        let shape: Vec<_> = all.iter().map(|r| (r.heading, r.depth)).collect();
        assert_eq!(shape, [(0, 0), (1, 1), (2, 1), (3, 0)]);
        assert!(all[0].has_children && all[0].expanded && !all[3].has_children);
        let folded = outline_rows(&tree, &|i| i == 0);
        let shape: Vec<_> = folded.iter().map(|r| (r.heading, r.expanded)).collect();
        assert_eq!(shape, [(0, false), (3, false)]);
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
