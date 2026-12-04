//! Line-oriented block parser implementing the Sumi dialect precedence
//! (`docs/design/document.md#block-parsing-precedence`).
//!
//! The algorithm follows the CommonMark reference two-phase design: each line
//! first matches the continuation conditions of the open containers, then tries
//! new block starts, then lands in the tip block. Extensions (front matter, block
//! math, tables, footnote definitions, `[TOC]`, callouts) hook into the same
//! loop. Ranges are tracked in bytes and converted to scalar offsets at the end.

use crate::ParseOptions;
use crate::block::{Align, BlockKind, CalloutKind, MathDelimiter};
use crate::html_block::{HtmlEnd, html_block_ends, html_block_start};
use std::ops::Range;

#[derive(Debug, Clone)]
pub(crate) struct RawBlock {
    pub kind: BlockKind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub start: usize,
    pub end: usize,
    pub marker: Range<usize>,
    pub lines: Vec<Range<usize>>,
    pub aux: Range<usize>,
    pub closing: Range<usize>,
    open: bool,
    last_line_blank: bool,
    /// List item / footnote content indent in columns; code fence indentation.
    indent: usize,
    html_end: Option<HtmlEnd>,
    /// Deleted during finalization (e.g. a paragraph consumed by definitions).
    pub removed: bool,
}

impl RawBlock {
    fn new(kind: BlockKind, parent: Option<usize>, start: usize) -> Self {
        Self {
            kind,
            parent,
            children: Vec::new(),
            start,
            end: start,
            marker: start..start,
            lines: Vec::new(),
            aux: start..start,
            closing: start..start,
            open: true,
            last_line_blank: false,
            indent: 0,
            html_end: None,
            removed: false,
        }
    }
}

/// Link reference definition found while parsing (byte ranges).
#[derive(Debug, Clone)]
pub(crate) struct RawLinkDef {
    pub block: usize,
    pub label: String,
    pub dest: String,
    pub title: String,
}

pub(crate) struct ParseOutput {
    pub blocks: Vec<RawBlock>,
    pub link_defs: Vec<RawLinkDef>,
}

enum Continue {
    Matched,
    NotMatched,
    LineConsumed,
}

pub(crate) struct BlockParser<'a> {
    src: &'a str,
    opts: &'a ParseOptions,
    blocks: Vec<RawBlock>,
    tip: usize,
    link_defs: Vec<RawLinkDef>,
    front_matter_close: Option<usize>,
    // line state
    line_start: usize,
    line_end: usize,
    pos: usize,
    column: usize,
    next_nonspace: usize,
    next_nonspace_column: usize,
    indent: usize,
    indented: bool,
    blank: bool,
    last_matched: usize,
    /// Set by block starts that consume their whole opening line.
    line_consumed_marker: bool,
}

fn is_space_or_tab(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

impl<'a> BlockParser<'a> {
    /// Parses `src`. `allow_front_matter` enables the file-start metadata block;
    /// `stop` is consulted at every line start where all blocks are closed and
    /// may end parsing early (returning the byte offset where it stopped).
    pub(crate) fn parse(
        src: &'a str,
        opts: &'a ParseOptions,
        allow_front_matter: bool,
        stop: &dyn Fn(usize) -> bool,
    ) -> (ParseOutput, Option<usize>) {
        let mut root = RawBlock::new(BlockKind::BlockQuote, None, 0);
        root.end = src.len();
        let mut parser = Self {
            src,
            opts,
            blocks: vec![root],
            tip: 0,
            link_defs: Vec::new(),
            front_matter_close: None,
            line_start: 0,
            line_end: 0,
            pos: 0,
            column: 0,
            next_nonspace: 0,
            next_nonspace_column: 0,
            indent: 0,
            indented: false,
            blank: false,
            last_matched: 0,
            line_consumed_marker: false,
        };
        if allow_front_matter {
            parser.front_matter_close = parser.find_front_matter();
        }
        let mut start = 0;
        let mut stopped = None;
        while start <= src.len() {
            if start > 0 && parser.tip == 0 && parser.last_open_child(0).is_none() && stop(start) {
                stopped = Some(start);
                break;
            }
            let end = src[start..].find('\n').map_or(src.len(), |i| start + i);
            parser.incorporate_line(start, end);
            if end == src.len() {
                break;
            }
            start = end + 1;
        }
        while parser.tip != 0 {
            let tip = parser.tip;
            parser.finalize(tip);
        }
        parser.finalize_root();
        (
            ParseOutput {
                blocks: parser.blocks,
                link_defs: parser.link_defs,
            },
            stopped,
        )
    }

    fn find_front_matter(&self) -> Option<usize> {
        if !self.opts.front_matter {
            return None;
        }
        let first = self.src.split('\n').next()?;
        if first.trim_end() != "---" {
            return None;
        }
        let mut offset = first.len() + 1;
        for line in self.src.get(offset..)?.split('\n') {
            let t = line.trim_end();
            if t == "---" || t == "..." {
                return Some(offset);
            }
            offset += line.len() + 1;
        }
        None
    }

    // ----- line cursor -------------------------------------------------------

    fn byte(&self, i: usize) -> Option<u8> {
        if i < self.line_end {
            Some(self.src.as_bytes()[i])
        } else {
            None
        }
    }

    fn find_next_nonspace(&mut self) {
        let mut i = self.pos;
        let mut col = self.column;
        while let Some(b) = self.byte(i) {
            match b {
                b' ' => col += 1,
                b'\t' => col += 4 - col % 4,
                _ => break,
            }
            i += 1;
        }
        self.next_nonspace = i;
        self.next_nonspace_column = col;
        self.indent = col - self.column;
        self.indented = self.indent >= 4;
        self.blank = i >= self.line_end;
    }

    fn advance_next_nonspace(&mut self) {
        self.pos = self.next_nonspace;
        self.column = self.next_nonspace_column;
    }

    /// Consumes `count` columns (tabs count to the next tab stop).
    fn advance_columns(&mut self, count: usize) {
        let target = self.column + count;
        while self.column < target {
            match self.byte(self.pos) {
                Some(b' ') => self.column += 1,
                Some(b'\t') => self.column += 4 - self.column % 4,
                _ => break,
            }
            self.pos += 1;
        }
    }

    fn advance_bytes(&mut self, count: usize) {
        for _ in 0..count {
            match self.byte(self.pos) {
                Some(b'\t') => self.column += 4 - self.column % 4,
                Some(_) => self.column += 1,
                None => break,
            }
            self.pos += 1;
        }
    }

    fn rest(&self) -> &'a str {
        &self.src[self.next_nonspace.min(self.line_end)..self.line_end]
    }

    // ----- tree helpers --------------------------------------------------------

    fn can_contain(parent: &BlockKind, child: &BlockKind) -> bool {
        match parent {
            BlockKind::BlockQuote | BlockKind::Callout(_) | BlockKind::FootnoteDef => {
                !matches!(child, BlockKind::ListItem { .. })
            }
            BlockKind::ListItem { .. } => !matches!(child, BlockKind::ListItem { .. }),
            BlockKind::List { .. } => matches!(child, BlockKind::ListItem { .. }),
            BlockKind::Table { .. } => matches!(child, BlockKind::TableRow { .. }),
            BlockKind::TableRow { .. } => matches!(child, BlockKind::TableCell { .. }),
            _ => false,
        }
    }

    fn add_child(&mut self, kind: BlockKind, start: usize) -> usize {
        while !Self::can_contain(&self.blocks[self.tip].kind, &kind) {
            let tip = self.tip;
            self.finalize(tip);
        }
        let parent = self.tip;
        let idx = self.blocks.len();
        self.blocks.push(RawBlock::new(kind, Some(parent), start));
        self.blocks[parent].children.push(idx);
        self.tip = idx;
        idx
    }

    fn close_unmatched(&mut self) {
        while self.tip != self.last_matched && self.tip != 0 {
            let tip = self.tip;
            self.finalize(tip);
        }
    }

    fn last_open_child(&self, idx: usize) -> Option<usize> {
        let &last = self.blocks[idx].children.last()?;
        self.blocks[last].open.then_some(last)
    }

    // ----- per line ------------------------------------------------------------

    fn incorporate_line(&mut self, start: usize, end: usize) {
        self.line_start = start;
        self.line_end = end;
        self.pos = start;
        self.column = 0;
        self.line_consumed_marker = false;
        let mut container = 0usize;

        while let Some(child) = self.last_open_child(container) {
            self.find_next_nonspace();
            match self.continue_block(child) {
                Continue::Matched => container = child,
                Continue::NotMatched => break,
                Continue::LineConsumed => return,
            }
        }
        self.last_matched = container;
        let all_closed = container == self.tip;

        let mut matched_leaf = self.accepts_raw_lines(container);
        while !matched_leaf {
            self.find_next_nonspace();
            match self.try_block_starts(container) {
                Some((idx, leaf)) => {
                    container = idx;
                    matched_leaf = leaf;
                }
                None => {
                    self.advance_next_nonspace();
                    break;
                }
            }
        }

        if self.line_consumed_marker {
            return;
        }
        let started_new = container != self.last_matched;
        if !all_closed
            && !started_new
            && !self.blank
            && matches!(self.blocks[self.tip].kind, BlockKind::Paragraph)
        {
            // Lazy paragraph continuation.
            let tip = self.tip;
            self.add_text_line(tip);
            return;
        }
        if !started_new {
            self.close_unmatched();
        }
        if self.blank {
            if let Some(&last) = self.blocks[container].children.last() {
                self.blocks[last].last_line_blank = true;
            }
        }
        if self.line_consumed_marker {
            return;
        }
        let kind = self.blocks[container].kind.clone();
        let last_line_blank = self.blank
            && !(matches!(kind, BlockKind::BlockQuote | BlockKind::Callout(_))
                || matches!(
                    kind,
                    BlockKind::CodeFence { .. } | BlockKind::MathBlock { .. }
                )
                || (matches!(kind, BlockKind::ListItem { .. })
                    && self.blocks[container].children.is_empty()
                    && self.blocks[container].start >= self.line_start));
        let mut cur = Some(container);
        while let Some(c) = cur {
            self.blocks[c].last_line_blank = last_line_blank;
            cur = self.blocks[c].parent;
            if cur == Some(0) {
                break;
            }
        }

        match kind {
            BlockKind::CodeFence { .. }
            | BlockKind::IndentedCode
            | BlockKind::MathBlock { .. }
            | BlockKind::FrontMatter => {
                self.add_literal_line(container);
            }
            BlockKind::HtmlBlock => {
                self.add_literal_line(container);
                if let Some(end) = self.blocks[container].html_end {
                    if html_block_ends(&self.src[self.line_start..self.line_end], end) {
                        self.finalize(container);
                    }
                }
            }
            BlockKind::Paragraph => {
                if !self.blank {
                    self.add_text_line(container);
                }
            }
            BlockKind::Table { .. } => {
                if !self.blank {
                    self.add_table_row(container, false);
                }
            }
            _ => {
                if !self.blank {
                    let start = self.next_nonspace;
                    let p = self.add_child(BlockKind::Paragraph, start);
                    self.add_text_line(p);
                }
            }
        }
    }

    fn accepts_raw_lines(&self, idx: usize) -> bool {
        matches!(
            self.blocks[idx].kind,
            BlockKind::CodeFence { .. }
                | BlockKind::IndentedCode
                | BlockKind::MathBlock { .. }
                | BlockKind::HtmlBlock
                | BlockKind::FrontMatter
        )
    }

    fn add_text_line(&mut self, idx: usize) {
        let start = self.next_nonspace.max(self.pos).min(self.line_end);
        let b = &mut self.blocks[idx];
        b.lines.push(start..self.line_end);
        b.end = self.line_end;
    }

    fn add_literal_line(&mut self, idx: usize) {
        let start = self.pos.min(self.line_end);
        let b = &mut self.blocks[idx];
        b.lines.push(start..self.line_end);
        b.end = self.line_end;
    }

    // ----- continuation --------------------------------------------------------

    fn continue_block(&mut self, idx: usize) -> Continue {
        let kind = self.blocks[idx].kind.clone();
        match kind {
            BlockKind::BlockQuote | BlockKind::Callout(_) => {
                if !self.indented && self.byte(self.next_nonspace) == Some(b'>') {
                    self.advance_next_nonspace();
                    self.advance_bytes(1);
                    if self.byte(self.pos).is_some_and(is_space_or_tab) {
                        self.advance_columns(1);
                    }
                    Continue::Matched
                } else {
                    Continue::NotMatched
                }
            }
            BlockKind::ListItem { .. } => {
                let item_indent = self.blocks[idx].indent;
                if self.blank {
                    if self.blocks[idx].children.is_empty() {
                        Continue::NotMatched
                    } else {
                        self.advance_next_nonspace();
                        Continue::Matched
                    }
                } else if self.indent >= item_indent {
                    self.advance_columns(item_indent);
                    Continue::Matched
                } else {
                    Continue::NotMatched
                }
            }
            BlockKind::FootnoteDef => {
                if self.blank {
                    self.advance_next_nonspace();
                    Continue::Matched
                } else if self.indent >= 4 {
                    self.advance_columns(4);
                    Continue::Matched
                } else {
                    Continue::NotMatched
                }
            }
            BlockKind::List { .. } => Continue::Matched,
            BlockKind::CodeFence {
                fence, fence_len, ..
            } => {
                let rest = self.rest();
                let run = rest.bytes().take_while(|&b| b == fence as u8).count();
                if !self.indented && run >= fence_len && rest[run..].trim().is_empty() {
                    let b = &mut self.blocks[idx];
                    b.closing = self.next_nonspace..self.line_end;
                    b.end = self.line_end;
                    if let BlockKind::CodeFence { closed, .. } = &mut b.kind {
                        *closed = true;
                    }
                    self.finalize(idx);
                    return Continue::LineConsumed;
                }
                let strip = self.blocks[idx].indent;
                let mut i = 0;
                while i < strip && self.byte(self.pos).is_some_and(|b| b == b' ') {
                    self.advance_bytes(1);
                    i += 1;
                }
                Continue::Matched
            }
            BlockKind::MathBlock { delimiter } => {
                let closer = match delimiter {
                    MathDelimiter::Dollars => "$$",
                    MathDelimiter::Brackets => "\\]",
                };
                if self.rest().trim_end() == closer {
                    let b = &mut self.blocks[idx];
                    b.closing = self.next_nonspace..self.line_end;
                    b.end = self.line_end;
                    self.finalize(idx);
                    return Continue::LineConsumed;
                }
                Continue::Matched
            }
            BlockKind::FrontMatter => {
                if Some(self.line_start) == self.front_matter_close {
                    let b = &mut self.blocks[idx];
                    b.closing = self.line_start..self.line_end;
                    b.end = self.line_end;
                    self.finalize(idx);
                    return Continue::LineConsumed;
                }
                Continue::Matched
            }
            BlockKind::IndentedCode => {
                if self.indented {
                    self.advance_columns(4);
                    Continue::Matched
                } else if self.blank {
                    self.advance_next_nonspace();
                    Continue::Matched
                } else {
                    Continue::NotMatched
                }
            }
            BlockKind::HtmlBlock => {
                if self.blank && self.blocks[idx].html_end == Some(HtmlEnd::BlankLine) {
                    Continue::NotMatched
                } else {
                    Continue::Matched
                }
            }
            BlockKind::Paragraph | BlockKind::Table { .. } => {
                if self.blank {
                    Continue::NotMatched
                } else {
                    Continue::Matched
                }
            }
            _ => Continue::NotMatched,
        }
    }

    // ----- block starts --------------------------------------------------------

    /// Tries block starts in precedence order. Returns the new container and
    /// whether it is a leaf that consumes the rest of the line.
    fn try_block_starts(&mut self, container: usize) -> Option<(usize, bool)> {
        let in_paragraph = matches!(self.blocks[container].kind, BlockKind::Paragraph);
        let in_table = matches!(self.blocks[container].kind, BlockKind::Table { .. });
        if self.indented {
            if !in_paragraph && !in_table && !self.blank {
                return self.start_indented_code();
            }
            return None;
        }
        let rest = self.rest();
        let first = rest.as_bytes().first().copied()?;
        if self.line_start == 0 && container == 0 && self.front_matter_close.is_some() {
            return self.start_front_matter();
        }
        if first == b'`' || first == b'~' {
            if let Some(r) = self.start_code_fence() {
                return Some(r);
            }
        }
        if first == b'$' || first == b'\\' {
            if let Some(r) = self.start_math_block() {
                return Some(r);
            }
        }
        if first == b'<' {
            if let Some(end) = html_block_start(rest, in_paragraph) {
                self.close_unmatched();
                let start = self.pos;
                let idx = self.add_child(BlockKind::HtmlBlock, start);
                self.blocks[idx].html_end = Some(end);
                return Some((idx, true));
            }
        }
        if first == b'>' {
            self.close_unmatched();
            let start = self.next_nonspace;
            self.advance_next_nonspace();
            self.advance_bytes(1);
            if self.byte(self.pos).is_some_and(is_space_or_tab) {
                self.advance_columns(1);
            }
            let idx = self.add_child(BlockKind::BlockQuote, start);
            self.blocks[idx].marker = start..self.pos;
            return Some((idx, false));
        }
        if in_paragraph {
            if let Some(r) = self.start_table(container) {
                return Some(r);
            }
            if let Some(r) = self.start_setext(container) {
                return Some(r);
            }
        }
        if is_thematic_break(rest) {
            self.close_unmatched();
            let start = self.next_nonspace;
            let idx = self.add_child(BlockKind::ThematicBreak, start);
            self.blocks[idx].marker = start..self.line_end;
            self.blocks[idx].end = self.line_end;
            self.pos = self.line_end;
            self.line_consumed_marker = true;
            self.finalize(idx);
            return Some((idx, true));
        }
        if let Some(r) = self.start_list_item(container) {
            return Some(r);
        }
        if first == b'#' {
            if let Some(r) = self.start_atx() {
                return Some(r);
            }
        }
        if first == b'[' && self.opts.footnotes {
            if let Some(r) = self.start_footnote_def() {
                return Some(r);
            }
        }
        None
    }

    fn start_front_matter(&mut self) -> Option<(usize, bool)> {
        let idx = self.add_child(BlockKind::FrontMatter, 0);
        self.blocks[idx].marker = 0..self.line_end;
        self.blocks[idx].end = self.line_end;
        self.pos = self.line_end;
        // The opening line is consumed here; body lines arrive via continuation.
        self.line_consumed_marker = true;
        Some((idx, true))
    }

    fn start_code_fence(&mut self) -> Option<(usize, bool)> {
        let rest = self.rest();
        let fence = rest.as_bytes()[0];
        let run = rest.bytes().take_while(|&b| b == fence).count();
        if run < 3 {
            return None;
        }
        let info = &rest[run..];
        if fence == b'`' && info.contains('`') {
            return None;
        }
        self.close_unmatched();
        let start = self.next_nonspace;
        let indent = self.indent;
        let idx = self.add_child(
            BlockKind::CodeFence {
                fence: fence as char,
                fence_len: run,
                closed: false,
            },
            start,
        );
        let info_start = start + run;
        let lead = info.len() - info.trim_start().len();
        let trimmed = info.trim();
        let b = &mut self.blocks[idx];
        b.indent = indent;
        b.marker = start..self.line_end;
        b.aux = info_start + lead..info_start + lead + trimmed.len();
        b.end = self.line_end;
        self.pos = self.line_end;
        self.line_consumed_marker = true;
        Some((idx, true))
    }

    fn start_math_block(&mut self) -> Option<(usize, bool)> {
        let rest = self.rest().trim_end();
        let (delimiter, closer) = if rest == "$$" {
            (MathDelimiter::Dollars, "$$")
        } else if rest == "\\[" && self.opts.latex_delimiters {
            (MathDelimiter::Brackets, "\\]")
        } else {
            return None;
        };
        // Only a block when a closing line exists; an unclosed `$$` stays text
        // so that it never swallows the rest of the document.
        let after = self.src.get(self.line_end + 1..).unwrap_or("");
        let has_closer = after.split('\n').any(|line| {
            line.trim_start_matches(|c: char| c == '>' || c == ' ' || c == '\t')
                .trim_end()
                == closer
        });
        if !has_closer || self.line_end >= self.src.len() {
            return None;
        }
        self.close_unmatched();
        let start = self.next_nonspace;
        let idx = self.add_child(BlockKind::MathBlock { delimiter }, start);
        self.blocks[idx].marker = start..self.line_end;
        self.blocks[idx].end = self.line_end;
        self.pos = self.line_end;
        self.line_consumed_marker = true;
        Some((idx, true))
    }

    fn start_table(&mut self, container: usize) -> Option<(usize, bool)> {
        if !self.opts.tables || self.blocks[container].lines.len() != 1 {
            return None;
        }
        let header = self.blocks[container].lines[0].clone();
        let header_text = &self.src[header.clone()];
        let delim_text = self.rest();
        if !header_text.contains('|') && !delim_text.contains('|') {
            return None;
        }
        let aligns = parse_delimiter_row(delim_text)?;
        let header_cells = split_cells(header_text);
        if header_cells.len() != aligns.len() {
            return None;
        }
        // Convert the paragraph into a table.
        let delim = self.next_nonspace..self.line_end;
        let b = &mut self.blocks[container];
        b.kind = BlockKind::Table { aligns };
        b.lines.clear();
        b.aux = delim;
        b.end = self.line_end;
        self.tip = container;
        let saved = (self.next_nonspace, self.line_start, self.line_end);
        // Header row from the former paragraph line.
        self.line_start = header.start;
        self.line_end = header.end;
        self.next_nonspace = header.start;
        self.add_table_row(container, true);
        (self.next_nonspace, self.line_start, self.line_end) = saved;
        self.blocks[container].end = self.line_end;
        self.pos = self.line_end;
        self.line_consumed_marker = true;
        Some((container, true))
    }

    fn add_table_row(&mut self, table: usize, header: bool) {
        let aligns = match &self.blocks[table].kind {
            BlockKind::Table { aligns } => aligns.clone(),
            _ => return,
        };
        let row_start = self.next_nonspace.min(self.line_end);
        let row_text = &self.src[row_start..self.line_end];
        let cells = split_cells(row_text);
        let row = self.blocks.len();
        let mut rb = RawBlock::new(BlockKind::TableRow { header }, Some(table), row_start);
        rb.end = self.line_end;
        rb.open = false;
        self.blocks.push(rb);
        self.blocks[table].children.push(row);
        for (i, cell) in cells.into_iter().enumerate() {
            let align = aligns.get(i).copied().unwrap_or_default();
            let mut cb = RawBlock::new(
                BlockKind::TableCell { align },
                Some(row),
                row_start + cell.start,
            );
            cb.end = row_start + cell.end;
            cb.lines = vec![row_start + cell.content.start..row_start + cell.content.end];
            cb.marker = row_start + cell.start..row_start + cell.end;
            cb.open = false;
            let ci = self.blocks.len();
            self.blocks.push(cb);
            self.blocks[row].children.push(ci);
        }
        self.blocks[table].end = self.line_end;
    }

    fn start_setext(&mut self, container: usize) -> Option<(usize, bool)> {
        let rest = self.rest().trim_end();
        let level = if !rest.is_empty() && rest.bytes().all(|b| b == b'=') {
            1
        } else if !rest.is_empty() && rest.bytes().all(|b| b == b'-') {
            2
        } else {
            return None;
        };
        self.close_unmatched();
        let b = &mut self.blocks[container];
        b.kind = BlockKind::Heading {
            level,
            setext: true,
        };
        b.closing = self.next_nonspace..self.line_end;
        b.end = self.line_end;
        self.pos = self.line_end;
        self.line_consumed_marker = true;
        self.finalize(container);
        Some((container, true))
    }

    fn start_list_item(&mut self, container: usize) -> Option<(usize, bool)> {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let in_paragraph = matches!(self.blocks[container].kind, BlockKind::Paragraph);
        let (ordered, start_num, delimiter, marker_len) = match bytes.first()? {
            b'-' | b'+' | b'*' => (false, 1u64, bytes[0] as char, 1usize),
            b'0'..=b'9' => {
                let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
                if digits > 9 {
                    return None;
                }
                let d = *bytes.get(digits)?;
                if d != b'.' && d != b')' {
                    return None;
                }
                let n: u64 = rest[..digits].parse().ok()?;
                (true, n, d as char, digits + 1)
            }
            _ => return None,
        };
        let after = &rest[marker_len..];
        if !(after.is_empty() || after.starts_with([' ', '\t'])) {
            return None;
        }
        let after_blank = after.trim().is_empty();
        if in_paragraph && (after_blank || (ordered && start_num != 1)) {
            return None;
        }
        self.close_unmatched();
        let marker_start = self.next_nonspace;
        let marker_offset = self.indent;
        self.advance_next_nonspace();
        self.advance_bytes(marker_len);
        let spaces_start_col = self.column;
        let saved = (self.pos, self.column);
        let mut padding_cols;
        loop {
            match self.byte(self.pos) {
                Some(b' ') | Some(b'\t') if self.column - spaces_start_col < 5 => {
                    self.advance_bytes(1);
                }
                _ => break,
            }
        }
        padding_cols = self.column - spaces_start_col;
        let rest_blank = self.byte(self.pos).is_none();
        if padding_cols >= 5 || padding_cols == 0 || rest_blank {
            // Content starts one column after the marker.
            (self.pos, self.column) = saved;
            if self.byte(self.pos).is_some_and(is_space_or_tab) {
                self.advance_columns(1);
            }
            padding_cols = 1;
        }
        let content_indent = marker_offset + marker_len + padding_cols;

        // Find or create the list.
        let need_list = match &self.blocks[self.tip].kind {
            BlockKind::List {
                ordered: o,
                delimiter: d,
                ..
            } => *o != ordered || *d != delimiter,
            _ => true,
        };
        if need_list {
            let list = self.add_child(
                BlockKind::List {
                    ordered,
                    start: start_num,
                    delimiter,
                    tight: true,
                },
                marker_start,
            );
            let _ = list;
        }
        let item = self.add_child(BlockKind::ListItem { task: None }, marker_start);
        let b = &mut self.blocks[item];
        b.indent = content_indent;
        b.marker = marker_start..self.pos;
        b.end = self.pos;
        Some((item, false))
    }

    fn start_atx(&mut self) -> Option<(usize, bool)> {
        let rest = self.rest();
        let level = rest.bytes().take_while(|&b| b == b'#').count();
        if level == 0 || level > 6 {
            return None;
        }
        let after = &rest[level..];
        let spaced = after.is_empty() || after.starts_with([' ', '\t']);
        if !spaced && (self.opts.strict || after.starts_with('#')) {
            return None;
        }
        self.close_unmatched();
        let start = self.next_nonspace;
        let idx = self.add_child(
            BlockKind::Heading {
                level: level as u8,
                setext: false,
            },
            start,
        );
        let content_start = start + level + (after.len() - after.trim_start().len());
        let line = &self.src[content_start..self.line_end];
        let mut content = line.trim_end();
        let mut closing = content_start + content.len()..content_start + content.len();
        // Closing sequence: spaces + #'s at the end (or the whole content).
        let hashes = content.bytes().rev().take_while(|&b| b == b'#').count();
        if hashes > 0 {
            let before = &content[..content.len() - hashes];
            if before.is_empty() || before.ends_with([' ', '\t']) {
                closing = content_start + before.trim_end().len()..content_start + content.len();
                content = before.trim_end();
            }
        }
        let mut aux = content_start + content.len()..content_start + content.len();
        // Attribute block `{#id .class key=value}` at the end.
        if content.ends_with('}') {
            if let Some(open) = content.rfind('{') {
                let attr = &content[open..];
                if open > 0 && content[..open].ends_with(' ') && !attr[1..].contains('{') {
                    aux = content_start + open..content_start + content.len();
                    content = content[..open].trim_end();
                }
            }
        }
        let b = &mut self.blocks[idx];
        b.marker = start..content_start;
        b.lines = vec![content_start..content_start + content.len()];
        b.closing = closing;
        b.aux = aux;
        b.end = self.line_end;
        self.pos = self.line_end;
        self.line_consumed_marker = true;
        self.finalize(idx);
        Some((idx, true))
    }

    fn start_footnote_def(&mut self) -> Option<(usize, bool)> {
        let rest = self.rest();
        let inner = rest.strip_prefix("[^")?;
        let close = inner.find("]:")?;
        let label = &inner[..close];
        if label.is_empty() || label.contains(|c: char| c.is_whitespace() || c == '[' || c == ']') {
            return None;
        }
        self.close_unmatched();
        let start = self.next_nonspace;
        let idx = self.add_child(BlockKind::FootnoteDef, start);
        self.advance_next_nonspace();
        self.advance_bytes(2 + close + 2);
        let b = &mut self.blocks[idx];
        b.aux = start + 2..start + 2 + close;
        while self.byte(self.pos).is_some_and(is_space_or_tab) {
            self.advance_bytes(1);
        }
        let b = &mut self.blocks[idx];
        b.marker = start..self.pos;
        b.end = self.pos;
        Some((idx, false))
    }

    fn start_indented_code(&mut self) -> Option<(usize, bool)> {
        self.close_unmatched();
        self.advance_columns(4);
        let start = self.pos;
        let idx = self.add_child(BlockKind::IndentedCode, start);
        Some((idx, true))
    }

    // ----- finalization --------------------------------------------------------

    fn finalize(&mut self, idx: usize) {
        let parent = self.blocks[idx].parent;
        self.blocks[idx].open = false;
        match self.blocks[idx].kind.clone() {
            BlockKind::Paragraph => self.finalize_paragraph(idx),
            BlockKind::IndentedCode => {
                let src = self.src;
                let b = &mut self.blocks[idx];
                while b
                    .lines
                    .last()
                    .is_some_and(|l| src[l.clone()].trim().is_empty())
                {
                    b.lines.pop();
                }
                b.end = b.lines.last().map_or(b.start, |l| l.end);
            }
            BlockKind::List { .. } => self.finalize_list(idx),
            BlockKind::ListItem { .. } => self.finalize_list_item(idx),
            BlockKind::BlockQuote => self.finalize_quote(idx),
            BlockKind::FootnoteDef => {
                let end = self.children_end(idx);
                let b = &mut self.blocks[idx];
                b.end = end.max(b.marker.end);
            }
            _ => {}
        }
        if let Some(p) = parent {
            self.tip = p;
        }
    }

    fn children_end(&self, idx: usize) -> usize {
        self.blocks[idx]
            .children
            .iter()
            .filter(|&&c| !self.blocks[c].removed)
            .map(|&c| self.blocks[c].end)
            .max()
            .unwrap_or(self.blocks[idx].start)
    }

    fn finalize_root(&mut self) {
        self.blocks[0].open = false;
    }

    fn finalize_paragraph(&mut self, idx: usize) {
        // Leading link reference definitions.
        loop {
            let lines = self.blocks[idx].lines.clone();
            if lines.is_empty() {
                break;
            }
            let Some((consumed_lines, def)) = parse_link_ref_def(self.src, &lines) else {
                break;
            };
            let def_start = lines[0].start;
            let def_end = lines[consumed_lines - 1].end;
            let parent = self.blocks[idx].parent;
            let mut rb = RawBlock::new(BlockKind::LinkRefDef, parent, def_start);
            rb.end = def_end;
            rb.open = false;
            rb.aux = def.label_range.clone();
            rb.lines = lines[..consumed_lines].to_vec();
            let new_idx = self.blocks.len();
            self.blocks.push(rb);
            if let Some(p) = parent {
                let pos = self.blocks[p]
                    .children
                    .iter()
                    .position(|&c| c == idx)
                    .unwrap_or(self.blocks[p].children.len());
                self.blocks[p].children.insert(pos, new_idx);
            }
            self.link_defs.push(RawLinkDef {
                block: new_idx,
                label: def.label,
                dest: def.dest,
                title: def.title,
            });
            let b = &mut self.blocks[idx];
            b.lines.drain(..consumed_lines);
            if let Some(first) = b.lines.first() {
                b.start = first.start;
            }
        }
        if self.blocks[idx].lines.is_empty() {
            self.remove_block(idx);
            return;
        }
        let b = &self.blocks[idx];
        if self.opts.toc
            && b.lines.len() == 1
            && self.src[b.lines[0].clone()]
                .trim()
                .eq_ignore_ascii_case("[toc]")
        {
            let line = b.lines[0].clone();
            let b = &mut self.blocks[idx];
            b.kind = BlockKind::Toc;
            b.marker = line;
            b.lines.clear();
            return;
        }
        let b = &mut self.blocks[idx];
        b.end = b.lines.last().map_or(b.end, |l| l.end);
    }

    fn remove_block(&mut self, idx: usize) {
        self.blocks[idx].removed = true;
        if let Some(p) = self.blocks[idx].parent {
            self.blocks[p].children.retain(|&c| c != idx);
        }
    }

    fn ends_with_blank_line(&self, mut idx: usize) -> bool {
        loop {
            if self.blocks[idx].last_line_blank {
                return true;
            }
            match &self.blocks[idx].kind {
                BlockKind::List { .. } | BlockKind::ListItem { .. } => {
                    match self.blocks[idx].children.last() {
                        Some(&c) => idx = c,
                        None => return false,
                    }
                }
                _ => return false,
            }
        }
    }

    fn finalize_list(&mut self, idx: usize) {
        let items = self.blocks[idx].children.clone();
        let mut tight = true;
        'outer: for (i, &item) in items.iter().enumerate() {
            if self.ends_with_blank_line(item) && i + 1 < items.len() {
                tight = false;
                break;
            }
            let children = self.blocks[item].children.clone();
            for (j, &child) in children.iter().enumerate() {
                if self.ends_with_blank_line(child)
                    && (i + 1 < items.len() || j + 1 < children.len())
                {
                    tight = false;
                    break 'outer;
                }
            }
        }
        let end = self.children_end(idx);
        let b = &mut self.blocks[idx];
        if let BlockKind::List { tight: t, .. } = &mut b.kind {
            *t = tight;
        }
        b.end = end;
    }

    fn finalize_list_item(&mut self, idx: usize) {
        let end = self.children_end(idx);
        let first_para = self.blocks[idx]
            .children
            .first()
            .copied()
            .filter(|&c| matches!(self.blocks[c].kind, BlockKind::Paragraph));
        let marker_end = self.blocks[idx].marker.end;
        {
            let b = &mut self.blocks[idx];
            b.end = end.max(b.marker.end);
        }
        if !self.opts.task_lists {
            return;
        }
        // Task checkbox: `[ ]`, `[x]` or `[X]` followed by whitespace or end of line,
        // either as the start of the first paragraph or alone after the marker.
        let check_at = |src: &str, at: usize| -> Option<bool> {
            let s = src.get(at..)?;
            let checked = if s.starts_with("[ ]") {
                false
            } else if s.starts_with("[x]") || s.starts_with("[X]") {
                true
            } else {
                return None;
            };
            let after = s[3..].chars().next();
            matches!(after, None | Some(' ' | '\t' | '\n')).then_some(checked)
        };
        if let Some(p) = first_para {
            let line0 = self.blocks[p].lines[0].clone();
            if line0.start == marker_end || self.blocks[p].start == marker_end {
                if let Some(checked) = check_at(self.src, line0.start) {
                    let box_range = line0.start..line0.start + 3;
                    let text = &self.src[box_range.end..line0.end];
                    let skip = text.len() - text.trim_start().len();
                    let new_start = box_range.end + skip;
                    self.blocks[idx].kind = BlockKind::ListItem {
                        task: Some(checked),
                    };
                    self.blocks[idx].aux = box_range;
                    let pb = &mut self.blocks[p];
                    if new_start >= line0.end && pb.lines.len() == 1 {
                        // Only the checkbox: the item has no paragraph.
                        self.remove_block(p);
                    } else {
                        pb.lines[0].start = new_start.min(line0.end);
                        pb.start = pb.lines[0].start;
                    }
                }
            }
        }
    }

    fn finalize_quote(&mut self, idx: usize) {
        let end = self.children_end(idx);
        {
            let b = &mut self.blocks[idx];
            b.end = end.max(b.marker.end);
        }
        if !self.opts.callouts {
            return;
        }
        let Some(&first) = self.blocks[idx].children.first() else {
            return;
        };
        if !matches!(self.blocks[first].kind, BlockKind::Paragraph) {
            return;
        }
        let line0 = self.blocks[first].lines[0].clone();
        let text = self.src[line0.clone()].trim_end();
        let Some(word) = text.strip_prefix("[!").and_then(|t| t.strip_suffix(']')) else {
            return;
        };
        let Some(kind) = CalloutKind::from_word(word) else {
            return;
        };
        self.blocks[idx].kind = BlockKind::Callout(kind);
        self.blocks[idx].aux = line0.start..line0.start + text.len();
        let pb = &mut self.blocks[first];
        pb.lines.remove(0);
        if let Some(l) = pb.lines.first() {
            pb.start = l.start;
        } else {
            self.remove_block(first);
        }
    }
}

/// Thematic break: 3+ of the same `*`, `-` or `_`, optionally separated by spaces.
pub fn is_thematic_break(rest: &str) -> bool {
    let mut marker = None;
    let mut count = 0;
    for c in rest.chars() {
        match c {
            ' ' | '\t' => {}
            '*' | '-' | '_' => {
                if marker.is_some_and(|m| m != c) {
                    return false;
                }
                marker = Some(c);
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

pub(crate) struct Cell {
    pub start: usize,
    pub end: usize,
    pub content: Range<usize>,
}

/// Splits a table row (byte offsets relative to `row`) into cells.
///
/// Pipes escaped with a backslash or inside code spans / `$` math do not split.
pub(crate) fn split_cells(row: &str) -> Vec<Cell> {
    let bytes = row.as_bytes();
    let mut i = 0;
    let len = row.trim_end().len();
    while i < len && is_space_or_tab(bytes[i]) {
        i += 1;
    }
    if i < len && bytes[i] == b'|' {
        i += 1;
    }
    let mut cells = Vec::new();
    let mut cell_start = i;
    let mut in_code: Option<usize> = None;
    let mut in_math = false;
    while i < len {
        let b = bytes[i];
        if b == b'\\' && in_code.is_none() {
            i += 2;
            continue;
        }
        if b == b'`' {
            let run = bytes[i..].iter().take_while(|&&c| c == b'`').count();
            match in_code {
                None => in_code = Some(run),
                Some(r) if r == run => in_code = None,
                _ => {}
            }
            i += run;
            continue;
        }
        if b == b'$' && in_code.is_none() {
            in_math = !in_math;
        }
        if b == b'|' && in_code.is_none() && !in_math {
            cells.push(make_cell(row, cell_start, i));
            cell_start = i + 1;
        }
        i += 1;
    }
    let end = len.min(row.len());
    if cell_start < end || cells.is_empty() || !row[..end].ends_with('|') {
        if !(cell_start >= end && row[..end].ends_with('|')) {
            cells.push(make_cell(row, cell_start, end));
        }
    }
    // An unterminated code span or math may have swallowed pipes; retry plainly.
    if (in_code.is_some() || in_math) && cells.len() <= 1 {
        return split_plain(row);
    }
    cells
}

fn split_plain(row: &str) -> Vec<Cell> {
    let bytes = row.as_bytes();
    let len = row.trim_end().len();
    let mut i = 0;
    while i < len && is_space_or_tab(bytes[i]) {
        i += 1;
    }
    if i < len && bytes[i] == b'|' {
        i += 1;
    }
    let mut cells = Vec::new();
    let mut start = i;
    while i < len {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'|' {
            cells.push(make_cell(row, start, i));
            start = i + 1;
        }
        i += 1;
    }
    if start < len {
        cells.push(make_cell(row, start, len));
    }
    cells
}

fn make_cell(row: &str, start: usize, end: usize) -> Cell {
    let text = &row[start..end];
    let lead = text.len() - text.trim_start().len();
    let trimmed = text.trim();
    let content = if trimmed.is_empty() {
        // Empty cell: the caret position sits after one padding space.
        let p = if end > start && row.as_bytes()[start] == b' ' {
            start + 1
        } else {
            start
        };
        p..p
    } else {
        start + lead..start + lead + trimmed.len()
    };
    Cell {
        start,
        end,
        content,
    }
}

/// Parses a GFM delimiter row.
pub(crate) fn parse_delimiter_row(row: &str) -> Option<Vec<Align>> {
    let cells = split_plain(row);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let t = row[cell.start..cell.end].trim();
        let left = t.starts_with(':');
        let right = t.ends_with(':') && t.len() > 1;
        let dashes = t.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            (false, false) => Align::None,
        });
    }
    Some(aligns)
}

pub(crate) struct LinkDef {
    pub label: String,
    pub label_range: Range<usize>,
    pub dest: String,
    pub title: String,
}

/// Parses one link reference definition at the start of paragraph `lines`.
/// Returns the number of lines consumed.
pub(crate) fn parse_link_ref_def(src: &str, lines: &[Range<usize>]) -> Option<(usize, LinkDef)> {
    // Join lines with '\n' keeping a map back to source.
    let mut joined = String::new();
    let mut map: Vec<(usize, usize)> = Vec::new(); // (joined offset, src offset) per line
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            joined.push('\n');
        }
        map.push((joined.len(), l.start));
        joined.push_str(&src[l.clone()]);
    }
    let to_src = |j: usize| -> usize {
        let line = map.iter().rposition(|&(jo, _)| jo <= j).unwrap_or(0);
        map[line].1 + (j - map[line].0)
    };
    let line_of = |j: usize| -> usize { map.iter().rposition(|&(jo, _)| jo <= j).unwrap_or(0) };
    let s = joined.as_str();
    let b = s.as_bytes();
    if b.first() != Some(&b'[') || b.get(1) == Some(&b'^') {
        return None;
    }
    // Label
    let mut i = 1;
    while i < b.len() && b[i] != b']' {
        if b[i] == b'\\' {
            i += 1;
        } else if b[i] == b'[' {
            return None;
        }
        i += 1;
    }
    if i >= b.len() || i > 1000 {
        return None;
    }
    let label = &s[1..i];
    if label.trim().is_empty() {
        return None;
    }
    let label_range = to_src(1)..to_src(i);
    i += 1;
    if b.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    let skip_ws = |mut i: usize, allow_newline: bool| -> (usize, bool) {
        let mut newline = false;
        while i < b.len() {
            match b[i] {
                b' ' | b'\t' => i += 1,
                b'\n' if allow_newline && !newline => {
                    newline = true;
                    i += 1;
                }
                _ => break,
            }
        }
        (i, newline)
    };
    (i, _) = skip_ws(i, true);
    // Destination
    let dest;
    if b.get(i) == Some(&b'<') {
        let close = s[i + 1..].find(['>', '\n', '<'])?;
        if b[i + 1 + close] != b'>' {
            return None;
        }
        dest = s[i + 1..i + 1 + close].to_owned();
        i += close + 2;
    } else {
        let start = i;
        let mut depth = 0i32;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 1,
                b'(' => depth += 1,
                b')' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                c if c.is_ascii_whitespace() || c < 0x20 => break,
                _ => {}
            }
            i += 1;
        }
        if i == start || depth != 0 {
            return None;
        }
        dest = s[start..i.min(s.len())].to_owned();
    }
    let after_dest = i;
    let end_of_line = |i: usize| -> Option<usize> {
        let (j, _) = skip_ws(i, false);
        (j >= b.len() || b[j] == b'\n').then_some(j)
    };
    // Optional title
    let (ti, _) = skip_ws(i, true);
    let mut title = String::new();
    let mut end = None;
    if ti > after_dest && ti < b.len() {
        if let Some(&q) = b.get(ti) {
            let close = match q {
                b'"' => Some(b'"'),
                b'\'' => Some(b'\''),
                b'(' => Some(b')'),
                _ => None,
            };
            if let Some(close) = close {
                let mut j = ti + 1;
                while j < b.len() && b[j] != close {
                    if b[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                if j < b.len() {
                    if let Some(e) = end_of_line(j + 1) {
                        title = s[ti + 1..j].to_owned();
                        end = Some(e);
                    }
                }
            }
        }
    }
    let end = match end {
        Some(e) => e,
        None => end_of_line(after_dest)?,
    };
    let last_line = if end >= b.len() {
        lines.len() - 1
    } else {
        line_of(end)
    };
    Some((
        last_line + 1,
        LinkDef {
            label: label.to_owned(),
            label_range,
            dest,
            title,
        },
    ))
}
