//! Natural-language text of a document, for spell checking
//! (`docs/design/settings.md#spell-checking-dictionaries`).
//!
//! Only paragraphs, headings and table cells hold prose. Code, math, URLs,
//! HTML tags, images, footnote labels, Emoji and markup delimiters are left
//! out. Formatting delimiters inside a word do not split it (`**bo**ld` reads
//! `bold`), and every piece of text maps back to document scalar offsets.
//!
//! The functions take a syntax tree and text instead of a
//! [`Document`](crate::Document) so that a snapshot can be processed off the
//! editing thread.

use std::ops::Range;
use sumi_syntax::{InlineKind, InlineToken, LinkForm, ParseOptions, SyntaxTree, block_inlines};
use sumi_text::{IndexedText, ScalarIndex};

/// Stands for skipped inline content (code, math, …) so that the words around
/// it stay apart.
const GAP: char = '\u{fffc}';

/// A run of prose that maps to one document range.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    /// Scalar range in [`ProseBlock::text`].
    text: Range<usize>,
    /// Scalar range in the document.
    doc: Range<usize>,
    /// Characters map one to one (false for entities).
    linear: bool,
}

/// One contiguous part of a word in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProsePart {
    /// Document scalar range.
    pub range: Range<usize>,
    /// Characters of the word this part shows.
    pub chars: usize,
}

/// The prose of one block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProseBlock {
    /// Checkable text.
    pub text: String,
    runs: Vec<Run>,
    len: usize,
}

impl ProseBlock {
    fn push(&mut self, shown: &str, doc: Range<usize>, linear: bool) {
        let n = shown.chars().count();
        if n == 0 {
            return;
        }
        self.text.push_str(shown);
        if let Some(last) = self.runs.last_mut()
            && linear
            && last.linear
            && last.doc.end == doc.start
        {
            last.doc.end = doc.end;
            last.text.end += n;
        } else {
            self.runs.push(Run {
                text: self.len..self.len + n,
                doc,
                linear,
            });
        }
        self.len += n;
    }

    fn separator(&mut self, c: char) {
        self.text.push(c);
        self.len += 1;
    }

    /// The document parts showing the scalar range `range` of [`Self::text`],
    /// in order. A word interrupted by hidden markup has several.
    #[must_use]
    pub fn parts(&self, range: &Range<usize>) -> Vec<ProsePart> {
        let first = self.runs.partition_point(|r| r.text.end <= range.start);
        self.runs[first..]
            .iter()
            .take_while(|r| r.text.start < range.end)
            .map(|r| {
                let a = range.start.max(r.text.start);
                let b = range.end.min(r.text.end);
                let doc = if r.linear {
                    r.doc.start + (a - r.text.start)..r.doc.start + (b - r.text.start)
                } else {
                    r.doc.clone()
                };
                ProsePart {
                    range: doc,
                    chars: b - a,
                }
            })
            .collect()
    }

    /// The offset in [`Self::text`] of document offset `doc`, if it touches
    /// prose of this block.
    #[must_use]
    pub fn offset_of(&self, doc: usize) -> Option<usize> {
        self.runs
            .iter()
            .find(|r| r.doc.start <= doc && doc <= r.doc.end)
            .map(|r| {
                if r.linear {
                    r.text.start + (doc - r.doc.start)
                } else if doc < r.doc.end {
                    r.text.start
                } else {
                    r.text.end
                }
            })
    }
}

/// The prose of block `idx`; `None` when the block holds no prose.
#[must_use]
pub fn prose_block(
    tree: &SyntaxTree,
    idx: usize,
    text: &IndexedText,
    index: &ScalarIndex<'_>,
    opts: &ParseOptions,
) -> Option<ProseBlock> {
    let block = tree.block(idx);
    if !block.kind.has_inline_content() || block.lines.is_empty() {
        return None;
    }
    let tokens = block_inlines(tree, idx, text.as_str(), index, opts);
    let mut w = Walker {
        text,
        lines: &block.lines,
        out: ProseBlock::default(),
        code: Vec::new(),
    };
    w.walk(&tokens, block.content_range());
    Some(w.out)
}

/// The prose blocks of a document in document order, computed lazily.
pub fn prose_blocks<'a>(
    tree: &'a SyntaxTree,
    text: &'a IndexedText,
    opts: &'a ParseOptions,
) -> impl Iterator<Item = ProseBlock> + 'a {
    let index = ScalarIndex::new(text.as_str());
    let mut order: Vec<usize> = (0..tree.blocks().len())
        .filter(|&i| tree.block(i).kind.has_inline_content())
        .collect();
    order.sort_by_key(|&i| tree.block(i).range.start);
    order
        .into_iter()
        .filter_map(move |i| prose_block(tree, i, text, &index, opts))
}

/// The prose block containing document offset `at`.
#[must_use]
pub fn prose_at(
    tree: &SyntaxTree,
    text: &IndexedText,
    opts: &ParseOptions,
    at: usize,
) -> Option<ProseBlock> {
    let idx = tree.block_at(at)?;
    prose_block(tree, idx, text, &ScalarIndex::new(text.as_str()), opts)
}

/// HTML elements whose content is not natural language.
fn is_code_element(name: &str) -> bool {
    matches!(
        name,
        "code" | "kbd" | "samp" | "var" | "tt" | "pre" | "script" | "style" | "math" | "svg"
    )
}

/// Name of an HTML tag, lowercase, and whether it closes an element.
fn tag_name(raw: &str) -> (String, bool) {
    let inner = raw.trim_start_matches('<');
    let close = inner.starts_with('/');
    let name = inner
        .trim_start_matches('/')
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    (name, close)
}

struct Walker<'a> {
    text: &'a IndexedText,
    lines: &'a [Range<usize>],
    out: ProseBlock,
    /// Open HTML elements whose content is skipped.
    code: Vec<String>,
}

impl Walker<'_> {
    /// Document text, without the container prefixes between content lines.
    fn source(&mut self, range: Range<usize>) {
        if !self.code.is_empty() || range.is_empty() {
            return;
        }
        let first = self.lines.partition_point(|l| l.end < range.start);
        for line in &self.lines[first..] {
            if line.start >= range.end {
                break;
            }
            let part = range.start.max(line.start)..range.end.min(line.end);
            if !part.is_empty() {
                let shown = self.text.slice(part.clone()).to_owned();
                self.out.push(&shown, part, true);
            }
            if line.end < range.end {
                self.out.separator('\n');
            }
        }
    }

    fn walk(&mut self, tokens: &[InlineToken], range: Range<usize>) {
        let mut pos = range.start;
        for t in tokens {
            if t.raw.start > pos {
                self.source(pos..t.raw.start);
            }
            self.token(t);
            pos = pos.max(t.raw.end);
        }
        self.source(pos..range.end.max(pos));
    }

    fn token(&mut self, t: &InlineToken) {
        match &t.kind {
            InlineKind::Text => self.source(t.raw.clone()),
            InlineKind::Escape => self.source(t.content.clone()),
            InlineKind::Entity { decoded } => {
                if self.code.is_empty() {
                    self.out.push(decoded, t.raw.clone(), false);
                }
            }
            InlineKind::SoftBreak | InlineKind::HardBreak => self.out.separator('\n'),
            InlineKind::InlineHtml => {
                let (name, close) = tag_name(self.text.slice(t.raw.clone()));
                if name == "br" {
                    self.out.separator('\n');
                } else if is_code_element(&name) {
                    self.out.separator(GAP);
                    if !close {
                        self.code.push(name);
                    } else if let Some(i) = self.code.iter().rposition(|n| *n == name) {
                        self.code.truncate(i);
                    }
                }
            }
            InlineKind::Code
            | InlineKind::InlineMath { .. }
            | InlineKind::Image { .. }
            | InlineKind::Autolink { .. }
            | InlineKind::Link {
                form: LinkForm::Angle,
                ..
            }
            | InlineKind::Emoji { .. }
            | InlineKind::FootnoteRef { .. }
            | InlineKind::HtmlComment => self.out.separator(GAP),
            InlineKind::Link { .. }
            | InlineKind::Emphasis
            | InlineKind::Strong
            | InlineKind::Strikethrough
            | InlineKind::Highlight
            | InlineKind::Subscript
            | InlineKind::Superscript
            | InlineKind::Underline => self.walk(&t.children, t.content.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use sumi_syntax::IdAllocator;

    fn parse(src: &str) -> (SyntaxTree, IndexedText, ParseOptions) {
        let opts = ParseOptions {
            inline_math: true,
            ..ParseOptions::default()
        };
        let tree = SyntaxTree::parse(src, &opts, &mut IdAllocator::new(), 0);
        (tree, IndexedText::new(src), opts)
    }

    fn blocks(src: &str) -> Vec<ProseBlock> {
        let (tree, text, opts) = parse(src);
        prose_blocks(&tree, &text, &opts).collect()
    }

    fn texts(src: &str) -> Vec<String> {
        blocks(src).into_iter().map(|b| b.text).collect()
    }

    /// Document text of `word`'s parts in the only block of `src`.
    fn doc_parts(src: &str, word: &str) -> Vec<String> {
        let b = blocks(src).remove(0);
        let at = b.text[..b.text.find(word).unwrap()].chars().count();
        let text = IndexedText::new(src);
        b.parts(&(at..at + word.chars().count()))
            .into_iter()
            .map(|p| text.slice(p.range).to_owned())
            .collect()
    }

    #[test]
    fn only_prose_blocks_are_collected() {
        let src = "---\ntitle: frontt\n---\n\n# Headd\n\nBody\n\n```rust\nfn codee() {}\n```\n\n    indentt\n\n$$\nmathh\n$$\n\n<div>htmll</div>\n\n| Aa | Bb |\n| -- | -- |\n| Cc | Dd |\n\n> Quote\n\n- Item\n\n[ref]: https://exmple.com \"Titlee\"\n";
        assert_eq!(
            texts(src),
            ["Headd", "Body", "Aa", "Bb", "Cc", "Dd", "Quote", "Item"]
        );
    }

    #[test]
    fn inline_code_math_urls_images_and_tags_are_skipped() {
        let src = "aa `codee` bb $mathh$ cc ![altt](imgg.png) dd <https://urll.com> ee [link](https://destt.com \"titl\") <b class=\"klass\">ff</b> <kbd>Ctrll</kbd> <!-- commentt --> gg https://baree.com hh";
        let t = texts(src).remove(0);
        for hidden in [
            "codee", "mathh", "altt", "imgg", "urll", "destt", "titl", "klass", "Ctrll",
            "commentt", "baree",
        ] {
            assert!(!t.contains(hidden), "{hidden} in {t:?}");
        }
        for word in ["aa", "bb", "cc", "dd", "ee", "link", "ff", "gg", "hh"] {
            assert!(t.contains(word), "{word} missing in {t:?}");
        }
    }

    #[test]
    fn formatting_inside_a_word_does_not_split_it() {
        assert_eq!(texts("a **wr**od b"), ["a wrod b"]);
        assert_eq!(doc_parts("a **wr**od b", "wrod"), ["wr", "od"]);
        assert_eq!(doc_parts("数 *wrod* b", "wrod"), ["wrod"]);
    }

    #[test]
    fn code_separates_the_words_around_it() {
        assert_eq!(texts("foo`x`bar"), [format!("foo{GAP}bar")]);
    }

    #[test]
    fn entities_and_escapes_are_read_as_shown() {
        assert_eq!(texts(r"don&rsquo;t can\'t"), ["don\u{2019}t can't"]);
        assert_eq!(
            doc_parts("don&rsquo;t", "don\u{2019}t"),
            ["don", "&rsquo;", "t"]
        );
    }

    #[test]
    fn container_prefixes_are_not_text() {
        assert_eq!(texts("> one\n> two"), ["one\ntwo"]);
        assert_eq!(doc_parts("> one\n> two", "two"), ["two"]);
    }

    #[test]
    fn finds_the_block_and_offset_of_a_position() {
        let src = "First\n\nSee **wrod** here";
        let (tree, text, opts) = parse(src);
        let at = src.find("rod").unwrap();
        let b = prose_at(&tree, &text, &opts, at).unwrap();
        assert_eq!(b.offset_of(at), Some(5));
        assert_eq!(&b.text[4..8], "wrod");
        // On a delimiter there is no prose.
        assert_eq!(b.offset_of(src.find("**").unwrap() + 1), None);
        let code = "```\nabc\n```";
        let (tree, text, opts) = parse(code);
        assert!(prose_at(&tree, &text, &opts, 5).is_none());
    }
}
