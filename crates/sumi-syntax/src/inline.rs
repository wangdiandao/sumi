//! Inline tokens for text leaves (paragraphs, headings, table cells).
//!
//! `pulldown-cmark` provides the CommonMark inline algorithm (delimiter runs,
//! links, code spans, entities, autolinks); Sumi post-processes the event
//! stream for its dialect: `==highlight==`, `<u>underline</u>`, Emoji
//! shortcodes, `\(…\)` math, bare URL autolinks, `$` math rules, image
//! attribute blocks and escapes/entities as explicit tokens so that markup ↔
//! visual mapping never assumes visible length equals source length
//! (`docs/design/document.md#markup-text-visual-text-mapping`).

use crate::ParseOptions;
use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag};
use std::ops::Range;

/// How a link destination was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkForm {
    /// `[text](dest)`
    Inline,
    /// `[text][label]`, `[label][]` or `[label]` resolved through a definition.
    Reference,
    /// `<https://…>`
    Angle,
}

/// Inline token kind.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InlineKind {
    /// Literal text.
    Text,
    /// Backslash escape: raw `\*`, content `*`.
    Escape,
    /// Character reference such as `&amp;`.
    Entity {
        /// Decoded text.
        decoded: String,
    },
    /// Soft line break (single LF inside a paragraph).
    SoftBreak,
    /// Hard break (two trailing spaces or backslash).
    HardBreak,
    /// `*a*` / `_a_`
    Emphasis,
    /// `**a**` / `__a__`
    Strong,
    /// `~~a~~`
    Strikethrough,
    /// `==a==` (optional extension)
    Highlight,
    /// `~a~` (optional extension)
    Subscript,
    /// `^a^` (optional extension)
    Superscript,
    /// `<u>a</u>`
    Underline,
    /// Code span.
    Code,
    /// Inline math `$…$`, `$$…$$` (inline) or `\(…\)`.
    InlineMath {
        /// Written with `$$`.
        double: bool,
    },
    /// Link.
    Link {
        /// Destination URL.
        dest: String,
        /// Title.
        title: String,
        /// Source form.
        form: LinkForm,
    },
    /// Image.
    Image {
        /// Source URL / path as written.
        dest: String,
        /// Title.
        title: String,
        /// Source form.
        form: LinkForm,
        /// `{width=50%}` attribute block directly after the image.
        attrs: Option<Range<usize>>,
    },
    /// Bare `www.`/URL autolink.
    Autolink {
        /// Destination URL.
        dest: String,
    },
    /// Emoji shortcode `:name:`.
    Emoji {
        /// Shortcode without colons.
        shortcode: String,
        /// Rendered glyph.
        glyph: &'static str,
    },
    /// Footnote reference `[^label]`.
    FootnoteRef {
        /// Label.
        label: String,
    },
    /// Raw inline HTML tag.
    InlineHtml,
    /// `<!-- … -->` comment (hidden or dimmed, never exported).
    HtmlComment,
}

impl InlineKind {
    /// Whether this token carries a formatting layer toggled by format commands.
    #[must_use]
    pub fn is_format(&self) -> bool {
        matches!(
            self,
            Self::Emphasis
                | Self::Strong
                | Self::Strikethrough
                | Self::Highlight
                | Self::Subscript
                | Self::Superscript
                | Self::Underline
                | Self::Code
        )
    }

    /// Atomic objects that are never split by character-level edits.
    #[must_use]
    pub fn is_atomic(&self) -> bool {
        matches!(
            self,
            Self::Image { .. }
                | Self::InlineMath { .. }
                | Self::Emoji { .. }
                | Self::FootnoteRef { .. }
        )
    }
}

/// An inline token with scalar ranges into the document text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineToken {
    /// Kind.
    pub kind: InlineKind,
    /// Full source range including delimiters.
    pub raw: Range<usize>,
    /// Range of the visible content (delimiters excluded).
    pub content: Range<usize>,
    /// Nested tokens (inside `content`).
    pub children: Vec<InlineToken>,
}

/// Prefix that prevents the first line of a leaf from being read as a block
/// start by `pulldown-cmark`; it decodes to a space and is removed again.
const GUARD: &str = "&#32;";

struct Mapper {
    /// Doc scalar offset for each byte offset of the joined string.
    byte_to_doc: Vec<usize>,
}

impl Mapper {
    fn new(lines: &[(usize, &str)], joined_len: usize) -> Self {
        let mut byte_to_doc = vec![0usize; joined_len + 1];
        let mut j = 0usize;
        // Guard bytes map to the first content position.
        let first = lines.first().map_or(0, |l| l.0);
        for slot in byte_to_doc.iter_mut().take(GUARD.len()) {
            *slot = first;
        }
        j += GUARD.len();
        for (i, (start, text)) in lines.iter().enumerate() {
            let mut scalar = *start;
            for (b, ch) in text.char_indices() {
                for k in 0..ch.len_utf8() {
                    byte_to_doc[j + b + k] = scalar;
                }
                scalar += 1;
            }
            j += text.len();
            byte_to_doc[j] = scalar; // the '\n' separator or the end
            if i + 1 < lines.len() {
                j += 1;
            }
        }
        if let Some(last) = byte_to_doc.get_mut(joined_len) {
            if *last == 0 && joined_len > GUARD.len() {
                *last = lines.last().map_or(0, |(s, t)| s + t.chars().count());
            }
        }
        Self { byte_to_doc }
    }

    fn map(&self, b: usize) -> usize {
        self.byte_to_doc[b.min(self.byte_to_doc.len() - 1)]
    }

    fn range(&self, r: &Range<usize>) -> Range<usize> {
        let r = r.start.max(GUARD.len())..r.end.max(GUARD.len());
        self.map(r.start)..self.map(r.end)
    }
}

/// Parses inline tokens for one text leaf.
///
/// `lines` are `(doc scalar start, text)` pairs of the leaf's content lines.
/// `resolve` resolves reference labels to `(dest, title)`.
pub fn parse_inlines(
    lines: &[(usize, &str)],
    opts: &ParseOptions,
    resolve: &dyn Fn(&str) -> Option<(String, String)>,
) -> Vec<InlineToken> {
    if lines.iter().all(|(_, t)| t.is_empty()) {
        return Vec::new();
    }
    let mut joined = String::from(GUARD);
    for (i, (_, text)) in lines.iter().enumerate() {
        if i > 0 {
            joined.push('\n');
        }
        joined.push_str(text);
    }
    let mapper = Mapper::new(lines, joined.len());
    let mut options = Options::empty();
    if opts.strikethrough {
        options |= Options::ENABLE_STRIKETHROUGH;
    }
    if opts.footnotes {
        options |= Options::ENABLE_FOOTNOTES;
    }
    if opts.inline_math {
        options |= Options::ENABLE_MATH;
    }
    let mut callback = |link: pulldown_cmark::BrokenLink<'_>| -> Option<(CowStr<'_>, CowStr<'_>)> {
        if link.reference.starts_with('^') {
            return None;
        }
        resolve(&link.reference).map(|(d, t)| (CowStr::from(d), CowStr::from(t)))
    };
    let parser = Parser::new_with_broken_link_callback(&joined, options, Some(&mut callback));
    let src = joined.as_str();

    struct Open {
        token: InlineToken,
        byte_raw: Range<usize>,
    }
    let mut stack: Vec<Open> = Vec::new();
    let mut top: Vec<InlineToken> = Vec::new();
    let push = |stack: &mut Vec<Open>, top: &mut Vec<InlineToken>, t: InlineToken| match stack
        .last_mut()
    {
        Some(open) => open.token.children.push(t),
        None => top.push(t),
    };
    let mut last_end = 0usize;
    for (event, range) in parser.into_offset_iter() {
        if range.end <= GUARD.len() && !matches!(event, Event::Start(_) | Event::End(_)) {
            continue;
        }
        let event_end = range.end;
        let is_start = matches!(event, Event::Start(_));
        let raw = mapper.range(&range);
        match event {
            Event::Start(tag) => {
                let kind = match tag {
                    Tag::Emphasis => Some(InlineKind::Emphasis),
                    Tag::Strong => Some(InlineKind::Strong),
                    Tag::Strikethrough => Some(InlineKind::Strikethrough),
                    Tag::Superscript => Some(InlineKind::Superscript),
                    Tag::Subscript => Some(InlineKind::Subscript),
                    Tag::Link {
                        link_type,
                        dest_url,
                        title,
                        ..
                    } => Some(InlineKind::Link {
                        dest: dest_url.into_string(),
                        title: title.into_string(),
                        form: link_form(link_type),
                    }),
                    Tag::Image {
                        link_type,
                        dest_url,
                        title,
                        ..
                    } => Some(InlineKind::Image {
                        dest: dest_url.into_string(),
                        title: title.into_string(),
                        form: link_form(link_type),
                        attrs: None,
                    }),
                    _ => None,
                };
                if let Some(kind) = kind {
                    stack.push(Open {
                        token: InlineToken {
                            kind,
                            raw: raw.clone(),
                            content: raw,
                            children: Vec::new(),
                        },
                        byte_raw: range,
                    });
                }
            }
            Event::End(end) => {
                use pulldown_cmark::TagEnd as E;
                if !matches!(
                    end,
                    E::Emphasis
                        | E::Strong
                        | E::Strikethrough
                        | E::Superscript
                        | E::Subscript
                        | E::Link
                        | E::Image
                ) {
                    continue;
                }
                let Some(mut open) = stack.pop() else {
                    continue;
                };
                open.token.content = content_range(&open.token, src, &open.byte_raw, &mapper);
                push(&mut stack, &mut top, open.token);
            }
            Event::Text(text) => {
                let source = &src[range.clone()];
                // pulldown-cmark reports `\*` as text `*` starting after the
                // backslash; an uncovered backslash right before marks an escape.
                let escaped = range.start > GUARD.len()
                    && range.start - 1 >= last_end
                    && src.as_bytes()[range.start - 1] == b'\\'
                    && source
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_punctuation());
                if escaped {
                    let first_len = source.chars().next().map_or(1, char::len_utf8);
                    let esc = mapper.range(&(range.start - 1..range.start + first_len));
                    push(
                        &mut stack,
                        &mut top,
                        InlineToken {
                            kind: InlineKind::Escape,
                            content: esc.start + 1..esc.end,
                            raw: esc,
                            children: Vec::new(),
                        },
                    );
                    if source.len() > first_len {
                        let rest = mapper.range(&(range.start + first_len..range.end));
                        push(&mut stack, &mut top, text_token(rest));
                    }
                    last_end = range.end;
                    continue;
                }
                let kind = if source == text.as_ref() {
                    InlineKind::Text
                } else if source.starts_with('&') {
                    InlineKind::Entity {
                        decoded: text.into_string(),
                    }
                } else {
                    InlineKind::Text
                };
                push(
                    &mut stack,
                    &mut top,
                    InlineToken {
                        kind,
                        raw: raw.clone(),
                        content: raw,
                        children: Vec::new(),
                    },
                );
            }
            Event::Code(_) => {
                let source = &src[range.clone()];
                let ticks = source.bytes().take_while(|&b| b == b'`').count();
                let inner = &source[ticks..source.len() - ticks];
                let strip = usize::from(
                    inner.len() >= 2
                        && inner.starts_with([' ', '\n'])
                        && inner.ends_with([' ', '\n'])
                        && !inner.trim().is_empty(),
                );
                let content =
                    mapper.range(&(range.start + ticks + strip..range.end - ticks - strip));
                push(
                    &mut stack,
                    &mut top,
                    InlineToken {
                        kind: InlineKind::Code,
                        raw,
                        content,
                        children: Vec::new(),
                    },
                );
            }
            Event::InlineMath(_) | Event::DisplayMath(_) => {
                let double = matches!(event, Event::DisplayMath(_));
                let d = if double { 2 } else { 1 };
                let content = mapper.range(&(range.start + d..range.end - d));
                push(
                    &mut stack,
                    &mut top,
                    InlineToken {
                        kind: InlineKind::InlineMath { double },
                        raw,
                        content,
                        children: Vec::new(),
                    },
                );
            }
            Event::Html(_) | Event::InlineHtml(_) => {
                let source = &src[range.clone()];
                let kind = if source.starts_with("<!--") {
                    InlineKind::HtmlComment
                } else {
                    InlineKind::InlineHtml
                };
                push(
                    &mut stack,
                    &mut top,
                    InlineToken {
                        kind,
                        raw: raw.clone(),
                        content: raw,
                        children: Vec::new(),
                    },
                );
            }
            Event::FootnoteReference(label) => push(
                &mut stack,
                &mut top,
                InlineToken {
                    kind: InlineKind::FootnoteRef {
                        label: label.into_string(),
                    },
                    raw: raw.clone(),
                    content: raw.start + 2..raw.end.saturating_sub(1).max(raw.start + 2),
                    children: Vec::new(),
                },
            ),
            Event::SoftBreak | Event::HardBreak => {
                let kind = if matches!(event, Event::SoftBreak) {
                    InlineKind::SoftBreak
                } else {
                    InlineKind::HardBreak
                };
                push(
                    &mut stack,
                    &mut top,
                    InlineToken {
                        kind,
                        raw: raw.clone(),
                        content: raw.end..raw.end,
                        children: Vec::new(),
                    },
                );
            }
            _ => {}
        }
        if !is_start {
            last_end = last_end.max(event_end);
        }
    }
    // Unbalanced (should not happen): flush.
    while let Some(open) = stack.pop() {
        push(&mut stack, &mut top, open.token);
    }
    let doc_text = DocText { lines };
    postprocess(&mut top, opts, &doc_text, false);
    top
}

fn link_form(t: LinkType) -> LinkForm {
    match t {
        LinkType::Inline => LinkForm::Inline,
        LinkType::Autolink | LinkType::Email => LinkForm::Angle,
        _ => LinkForm::Reference,
    }
}

fn content_range(
    token: &InlineToken,
    src: &str,
    byte_raw: &Range<usize>,
    mapper: &Mapper,
) -> Range<usize> {
    let raw = &token.raw;
    let delim = |n: usize| raw.start + n..raw.end.saturating_sub(n).max(raw.start + n);
    match &token.kind {
        InlineKind::Emphasis | InlineKind::Subscript | InlineKind::Superscript => delim(1),
        InlineKind::Strong => delim(2),
        InlineKind::Strikethrough => {
            let s = &src[byte_raw.clone()];
            if s.starts_with("~~") {
                delim(2)
            } else {
                delim(1)
            }
        }
        InlineKind::Link { form, .. } | InlineKind::Image { form, .. } => {
            let open = if matches!(token.kind, InlineKind::Image { .. }) {
                2
            } else {
                1
            };
            if *form == LinkForm::Angle {
                return delim(1);
            }
            // Content ends at the bracket that closes the link text.
            let s = &src[byte_raw.clone()];
            let mut depth = 0i32;
            let mut close = None;
            let mut iter = s.char_indices().skip(open - 1);
            while let Some((i, c)) = iter.next() {
                match c {
                    '\\' => {
                        iter.next();
                    }
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let start = raw.start + open;
            match close {
                Some(c) => start..mapper.map(byte_raw.start + c).max(start),
                None => start..raw.end,
            }
        }
        _ => raw.clone(),
    }
}

/// Access to the leaf's source text by doc scalar offset.
struct DocText<'a> {
    lines: &'a [(usize, &'a str)],
}

impl DocText<'_> {
    fn slice(&self, r: Range<usize>) -> String {
        let mut out = String::new();
        for (i, (start, text)) in self.lines.iter().enumerate() {
            let len = text.chars().count();
            let end = start + len;
            if i > 0 && r.start < *start && r.end >= *start {
                out.push('\n');
            }
            if r.end <= *start || r.start >= end {
                if r.start == end && r.end > end && i + 1 < self.lines.len() {
                    // separator only
                }
                continue;
            }
            let a = r.start.max(*start) - start;
            let b = r.end.min(end) - start;
            out.extend(text.chars().skip(a).take(b - a));
        }
        out
    }
}

fn is_text_like(k: &InlineKind) -> bool {
    matches!(
        k,
        InlineKind::Text | InlineKind::Escape | InlineKind::Entity { .. }
    )
}

fn postprocess(
    tokens: &mut Vec<InlineToken>,
    opts: &ParseOptions,
    doc: &DocText<'_>,
    in_link: bool,
) {
    for t in tokens.iter_mut() {
        let link = in_link || matches!(t.kind, InlineKind::Link { .. });
        if !matches!(t.kind, InlineKind::Code | InlineKind::InlineMath { .. }) {
            postprocess(&mut t.children, opts, doc, link);
        }
    }
    merge_text(tokens);
    validate_dollar_math(tokens, opts, doc);
    if opts.latex_delimiters {
        split_latex_math(tokens, doc);
    }
    pair_underline(tokens, doc);
    if opts.highlight {
        pair_delimiter(tokens, doc, "==", InlineKind::Highlight);
    }
    single_tilde(tokens, opts, doc);
    if opts.superscript {
        split_pattern(tokens, doc, find_superscript);
    }
    if opts.subscript {
        split_pattern(tokens, doc, find_subscript);
    }
    if opts.footnotes {
        split_pattern(tokens, doc, find_footnote_ref);
    }
    if opts.emoji {
        split_pattern(tokens, doc, find_emoji);
    }
    if opts.autolink && !in_link {
        split_pattern(tokens, doc, find_bare_url);
    }
    attach_image_attrs(tokens, doc);
}

fn merge_text(tokens: &mut Vec<InlineToken>) {
    let mut out: Vec<InlineToken> = Vec::with_capacity(tokens.len());
    for t in tokens.drain(..) {
        if let Some(last) = out.last_mut() {
            if last.kind == InlineKind::Text
                && t.kind == InlineKind::Text
                && last.raw.end == t.raw.start
            {
                last.raw.end = t.raw.end;
                last.content.end = t.content.end;
                continue;
            }
        }
        out.push(t);
    }
    *tokens = out;
}

fn text_token(r: Range<usize>) -> InlineToken {
    InlineToken {
        kind: InlineKind::Text,
        raw: r.clone(),
        content: r,
        children: Vec::new(),
    }
}

fn validate_dollar_math(tokens: &mut Vec<InlineToken>, opts: &ParseOptions, doc: &DocText<'_>) {
    if opts.legacy_inline_math {
        return;
    }
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens.drain(..) {
        if let InlineKind::InlineMath { double: false } = t.kind {
            let inner = doc.slice(t.content.clone());
            let after = doc.slice(t.raw.end..t.raw.end + 1);
            let bad = inner.starts_with(char::is_whitespace)
                || inner.ends_with(char::is_whitespace)
                || inner.is_empty()
                || after.starts_with(|c: char| c.is_ascii_digit());
            if bad {
                out.push(text_token(t.raw));
                continue;
            }
        }
        out.push(t);
    }
    *tokens = out;
    merge_text(tokens);
}

/// Splits text-like runs on `\(` … `\)` pairs.
fn split_latex_math(tokens: &mut Vec<InlineToken>, doc: &DocText<'_>) {
    let mut i = 0;
    while i < tokens.len() {
        if !is_text_like(&tokens[i].kind) {
            i += 1;
            continue;
        }
        // Contiguous run of text-like tokens.
        let mut j = i;
        while j + 1 < tokens.len()
            && is_text_like(&tokens[j + 1].kind)
            && tokens[j + 1].raw.start == tokens[j].raw.end
        {
            j += 1;
        }
        let run = tokens[i].raw.start..tokens[j].raw.end;
        let s = doc.slice(run.clone());
        if let Some(open) = s.find("\\(") {
            if let Some(close_rel) = s[open + 2..].find("\\)") {
                let open_s = run.start + s[..open].chars().count();
                let close_s = open_s + 2 + s[open + 2..open + 2 + close_rel].chars().count();
                let math = InlineToken {
                    kind: InlineKind::InlineMath { double: false },
                    raw: open_s..close_s + 2,
                    content: open_s + 2..close_s,
                    children: Vec::new(),
                };
                let mut replacement = Vec::new();
                if open_s > run.start {
                    replacement.push(text_token(run.start..open_s));
                }
                replacement.push(math);
                if close_s + 2 < run.end {
                    replacement.push(text_token(close_s + 2..run.end));
                }
                let n = replacement.len();
                tokens.splice(i..=j, replacement);
                i += n.saturating_sub(1);
                continue;
            }
        }
        i = j + 1;
    }
}

fn pair_underline(tokens: &mut Vec<InlineToken>, doc: &DocText<'_>) {
    let is_tag = |t: &InlineToken, tag: &str| {
        t.kind == InlineKind::InlineHtml && doc.slice(t.raw.clone()).eq_ignore_ascii_case(tag)
    };
    let mut i = 0;
    while i < tokens.len() {
        if is_tag(&tokens[i], "<u>") {
            if let Some(off) = tokens[i + 1..].iter().position(|t| is_tag(t, "</u>")) {
                let j = i + 1 + off;
                let raw = tokens[i].raw.start..tokens[j].raw.end;
                let content = tokens[i].raw.end..tokens[j].raw.start;
                let children: Vec<InlineToken> = tokens.drain(i + 1..j).collect();
                tokens.drain(i..i + 2);
                tokens.insert(
                    i,
                    InlineToken {
                        kind: InlineKind::Underline,
                        raw,
                        content,
                        children,
                    },
                );
            }
        }
        i += 1;
    }
}

/// Pairs a symmetric delimiter (e.g. `==`) found inside text tokens of one sibling list.
fn pair_delimiter(tokens: &mut Vec<InlineToken>, doc: &DocText<'_>, delim: &str, kind: InlineKind) {
    let dlen = delim.chars().count();
    loop {
        // Find candidate positions (token index, scalar pos).
        let mut positions: Vec<(usize, usize)> = Vec::new();
        for (ti, t) in tokens.iter().enumerate() {
            if t.kind != InlineKind::Text {
                continue;
            }
            let s = doc.slice(t.raw.clone());
            let mut from = 0;
            while let Some(p) = s[from..].find(delim) {
                let byte = from + p;
                positions.push((ti, t.raw.start + s[..byte].chars().count()));
                from = byte + delim.len();
            }
        }
        let mut found = None;
        'outer: for (a, &(ti, pa)) in positions.iter().enumerate() {
            let after = doc.slice(pa + dlen..pa + dlen + 1);
            if after.is_empty() || after.starts_with(char::is_whitespace) {
                continue;
            }
            for &(tj, pb) in &positions[a + 1..] {
                if pb < pa + dlen + 1 {
                    continue;
                }
                let before = doc.slice(pb - 1..pb);
                if before.starts_with(char::is_whitespace) {
                    continue;
                }
                found = Some((ti, pa, tj, pb));
                break 'outer;
            }
        }
        let Some((ti, pa, tj, pb)) = found else {
            return;
        };
        // Split the boundary tokens and wrap.
        let open_tok = tokens[ti].clone();
        let close_tok = tokens[tj].clone();
        let mut inner: Vec<InlineToken> = Vec::new();
        if ti == tj {
            inner.push(text_token(pa + dlen..pb));
        } else {
            if open_tok.raw.end > pa + dlen {
                inner.push(text_token(pa + dlen..open_tok.raw.end));
            }
            inner.extend(tokens[ti + 1..tj].iter().cloned());
            if pb > close_tok.raw.start {
                inner.push(text_token(close_tok.raw.start..pb));
            }
        }
        let wrapped = InlineToken {
            kind: kind.clone(),
            raw: pa..pb + dlen,
            content: pa + dlen..pb,
            children: inner,
        };
        let mut replacement = Vec::new();
        if pa > open_tok.raw.start {
            replacement.push(text_token(open_tok.raw.start..pa));
        }
        replacement.push(wrapped);
        if close_tok.raw.end > pb + dlen {
            replacement.push(text_token(pb + dlen..close_tok.raw.end));
        }
        tokens.splice(ti..=tj, replacement);
    }
}

type Finder = fn(&str) -> Option<(usize, usize, InlineKind, Range<usize>)>;

/// Splits text tokens on a pattern; the finder returns byte start/end within
/// the text, the kind, and the content range relative (in scalars) to the match.
fn split_pattern(tokens: &mut Vec<InlineToken>, doc: &DocText<'_>, finder: Finder) {
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].kind != InlineKind::Text {
            i += 1;
            continue;
        }
        let raw = tokens[i].raw.clone();
        let s = doc.slice(raw.clone());
        if let Some((bs, be, kind, content_rel)) = finder(&s) {
            let ms = raw.start + s[..bs].chars().count();
            let me = ms + s[bs..be].chars().count();
            let mut replacement = Vec::new();
            if ms > raw.start {
                replacement.push(text_token(raw.start..ms));
            }
            let content = ms + content_rel.start..ms + content_rel.end;
            let children = if kind.is_format() && !content.is_empty() {
                vec![text_token(content.clone())]
            } else {
                Vec::new()
            };
            replacement.push(InlineToken {
                kind,
                raw: ms..me,
                content,
                children,
            });
            if me < raw.end {
                replacement.push(text_token(me..raw.end));
            }
            let n = replacement.len();
            tokens.splice(i..=i, replacement);
            i += n - 1;
            continue;
        }
        i += 1;
    }
}

/// GFM reads `~a~` as strikethrough; in Sumi a single tilde is subscript when
/// enabled (non-empty, no whitespace) and plain text otherwise.
fn single_tilde(tokens: &mut Vec<InlineToken>, opts: &ParseOptions, doc: &DocText<'_>) {
    let mut out = Vec::with_capacity(tokens.len());
    for mut t in tokens.drain(..) {
        if t.kind == InlineKind::Strikethrough && !doc.slice(t.raw.clone()).starts_with("~~") {
            let inner = doc.slice(t.content.clone());
            if opts.subscript && !inner.is_empty() && !inner.contains(char::is_whitespace) {
                t.kind = InlineKind::Subscript;
                out.push(t);
            } else {
                out.push(text_token(t.raw.start..t.content.start));
                out.append(&mut t.children);
                out.push(text_token(t.content.end..t.raw.end));
            }
            continue;
        }
        out.push(t);
    }
    *tokens = out;
    merge_text(tokens);
}

fn find_superscript(s: &str) -> Option<(usize, usize, InlineKind, Range<usize>)> {
    find_single_delim(s, '^', InlineKind::Superscript)
}

fn find_subscript(s: &str) -> Option<(usize, usize, InlineKind, Range<usize>)> {
    find_single_delim(s, '~', InlineKind::Subscript)
}

/// `^x^` / `~x~`: non-empty, no whitespace, single line, not doubled.
fn find_single_delim(
    s: &str,
    d: char,
    kind: InlineKind,
) -> Option<(usize, usize, InlineKind, Range<usize>)> {
    let mut from = 0;
    while let Some(p) = s[from..].find(d) {
        let start = from + p;
        let rest = &s[start + 1..];
        if !rest.starts_with(d) && !s[..start].ends_with(d) {
            if let Some(close) = rest.find(d) {
                let inner = &rest[..close];
                if !inner.is_empty() && !inner.contains(char::is_whitespace) {
                    let n = inner.chars().count();
                    return Some((start, start + close + 2, kind, 1..1 + n));
                }
            }
        }
        from = start + 1;
    }
    None
}

fn find_footnote_ref(s: &str) -> Option<(usize, usize, InlineKind, Range<usize>)> {
    let start = s.find("[^")?;
    let rest = &s[start + 2..];
    let close = rest.find(']')?;
    let label = &rest[..close];
    if label.is_empty() || label.contains(char::is_whitespace) || label.contains('[') {
        return None;
    }
    let n = label.chars().count();
    Some((
        start,
        start + 2 + close + 1,
        InlineKind::FootnoteRef {
            label: label.to_owned(),
        },
        2..2 + n,
    ))
}

fn find_emoji(s: &str) -> Option<(usize, usize, InlineKind, Range<usize>)> {
    let mut from = 0;
    while let Some(p) = s[from..].find(':') {
        let start = from + p;
        let rest = &s[start + 1..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '+' || c == '-'))
            .unwrap_or(rest.len());
        if len > 0 && rest[len..].starts_with(':') {
            let name = &rest[..len];
            if let Some(e) = emojis::get_by_shortcode(name) {
                let n = name.chars().count();
                return Some((
                    start,
                    start + len + 2,
                    InlineKind::Emoji {
                        shortcode: name.to_owned(),
                        glyph: e.as_str(),
                    },
                    1..1 + n,
                ));
            }
        }
        from = start + 1;
    }
    None
}

fn find_bare_url(s: &str) -> Option<(usize, usize, InlineKind, Range<usize>)> {
    let candidates = ["https://", "http://", "www."];
    let start = candidates
        .iter()
        .filter_map(|c| {
            let mut from = 0;
            while let Some(p) = s[from..].find(c) {
                let at = from + p;
                let prev = s[..at].chars().next_back();
                if prev.is_none_or(|ch| ch.is_whitespace() || "*_~(".contains(ch)) {
                    return Some(at);
                }
                from = at + c.len();
            }
            None
        })
        .min()?;
    let rest = &s[start..];
    let mut end = rest
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(rest.len());
    // Trailing punctuation is not part of the URL.
    while end > 0 && rest[..end].ends_with(['.', ',', ':', ';', '!', '?', '"', '\'', '*', '_', '~'])
    {
        end -= 1;
    }
    // Unbalanced trailing parenthesis.
    while rest[..end].ends_with(')')
        && rest[..end].matches(')').count() > rest[..end].matches('(').count()
    {
        end -= 1;
    }
    let url = &rest[..end];
    let host = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    if host.is_empty() || !host.contains('.') && url.starts_with("www.") {
        return None;
    }
    if host.is_empty() {
        return None;
    }
    let dest = if url.starts_with("www.") {
        format!("http://{url}")
    } else {
        url.to_owned()
    };
    let n = url.chars().count();
    Some((start, start + end, InlineKind::Autolink { dest }, 0..n))
}

fn attach_image_attrs(tokens: &mut Vec<InlineToken>, doc: &DocText<'_>) {
    let mut i = 0;
    while i + 1 < tokens.len() {
        let is_image = matches!(tokens[i].kind, InlineKind::Image { .. });
        if is_image
            && tokens[i + 1].kind == InlineKind::Text
            && tokens[i + 1].raw.start == tokens[i].raw.end
        {
            let next = tokens[i + 1].raw.clone();
            let s = doc.slice(next.clone());
            if s.starts_with('{') {
                if let Some(close) = s.find('}') {
                    let n = s[..=close].chars().count();
                    let attr = next.start..next.start + n;
                    if let InlineKind::Image { attrs, .. } = &mut tokens[i].kind {
                        *attrs = Some(attr.clone());
                    }
                    tokens[i].raw.end = attr.end;
                    if attr.end >= next.end {
                        tokens.remove(i + 1);
                    } else {
                        tokens[i + 1].raw.start = attr.end;
                        tokens[i + 1].content.start = attr.end;
                    }
                }
            }
        }
        i += 1;
    }
}

/// Visible text of a token list (content without hidden delimiters).
#[must_use]
pub fn visible_text(tokens: &[InlineToken], source: &dyn Fn(Range<usize>) -> String) -> String {
    let mut out = String::new();
    for t in tokens {
        match &t.kind {
            InlineKind::Text => out.push_str(&source(t.raw.clone())),
            InlineKind::Escape => out.push_str(&source(t.content.clone())),
            InlineKind::Entity { decoded } => out.push_str(decoded),
            InlineKind::SoftBreak | InlineKind::HardBreak => out.push('\n'),
            InlineKind::Code | InlineKind::InlineMath { .. } => {
                out.push_str(&source(t.content.clone()))
            }
            InlineKind::Emoji { glyph, .. } => out.push_str(glyph),
            InlineKind::FootnoteRef { label } => out.push_str(label),
            InlineKind::Autolink { .. } => out.push_str(&source(t.raw.clone())),
            InlineKind::InlineHtml | InlineKind::HtmlComment => {}
            InlineKind::Image { .. } => out.push_str(&visible_text(&t.children, source)),
            _ => out.push_str(&visible_text(&t.children, source)),
        }
    }
    out
}
