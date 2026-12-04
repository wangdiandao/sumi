//! Syntax tree with scalar ranges, incremental reparse and node identity reuse
//! (`docs/design/document.md#parsing-serialization-text-fidelity`).

use crate::ParseOptions;
use crate::block::{Block, BlockKind, NodeId};
use crate::parser::{BlockParser, ParseOutput, RawBlock};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use sumi_text::ScalarIndex;

/// Allocates never-reused node IDs for one document session.
#[derive(Debug, Clone, Default)]
pub struct IdAllocator {
    next: u64,
}

impl IdAllocator {
    /// Creates an allocator starting at 1.
    #[must_use]
    pub fn new() -> Self {
        Self { next: 1 }
    }

    /// Returns a fresh ID.
    pub fn allocate(&mut self) -> NodeId {
        if self.next == 0 {
            self.next = 1;
        }
        let id = NodeId(self.next);
        self.next += 1;
        id
    }
}

/// A resolved link reference definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDefinition {
    /// Destination URL as written.
    pub dest: String,
    /// Title (may be empty).
    pub title: String,
    /// The defining block.
    pub node: NodeId,
}

/// Normalizes a reference label: trim, collapse internal whitespace, case-fold
/// (`docs/design/document.md#links-references-footnotes`).
#[must_use]
pub fn normalize_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A single contiguous text change, in scalar offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChange {
    /// Start of the change (same in old and new text).
    pub start: usize,
    /// End of the replaced range in the old text.
    pub old_end: usize,
    /// End of the replacement in the new text.
    pub new_end: usize,
}

impl TextChange {
    fn delta(self) -> isize {
        self.new_end as isize - self.old_end as isize
    }

    /// Maps an old position into the new text (positions inside the replaced
    /// range collapse to its start).
    #[must_use]
    pub fn map(self, pos: usize) -> usize {
        if pos <= self.start {
            pos
        } else if pos >= self.old_end {
            (pos as isize + self.delta()) as usize
        } else {
            self.start
        }
    }

    /// Smallest change covering both `self` (applied first) and `next`.
    #[must_use]
    pub fn compose(self, next: Self) -> Self {
        // Express both in terms of the original text and the final text.
        let start = self.start.min(next.start);
        // End in the intermediate text covered by either change.
        let mid_end = self.new_end.max(next.old_end);
        let old_end = (mid_end as isize - self.delta()) as usize;
        let old_end = old_end.max(self.old_end);
        let new_end = (mid_end as isize + next.delta()) as usize;
        let new_end = new_end.max(next.new_end);
        Self {
            start,
            old_end,
            new_end,
        }
    }
}

/// Node-level summary of a reparse, used for derived-result invalidation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeDiff {
    /// Nodes that did not exist before.
    pub added: Vec<NodeId>,
    /// Nodes that no longer exist (their IDs are permanently retired).
    pub removed: Vec<NodeId>,
    /// Surviving nodes whose text changed.
    pub changed: Vec<NodeId>,
    /// Scalar range (in the new text) that was reparsed.
    pub reparsed: Range<usize>,
}

/// Parsed block structure of one document revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxTree {
    blocks: Vec<Block>,
    roots: Vec<usize>,
    index: HashMap<NodeId, usize>,
    link_defs: HashMap<String, LinkDefinition>,
    footnote_defs: HashMap<String, NodeId>,
    len: usize,
    revision: u64,
}

struct Converted {
    blocks: Vec<Block>,
    roots: Vec<usize>,
    defs: Vec<(usize, String, String, String)>,
}

/// Converts raw byte-range blocks into pre-order scalar blocks.
fn convert(output: &ParseOutput, index: &ScalarIndex<'_>, base: usize) -> Converted {
    let raw = &output.blocks;
    let mut blocks = Vec::new();
    let mut roots = Vec::new();
    let mut map: HashMap<usize, usize> = HashMap::new();
    let to = |b: usize| index.to_scalar(b) + base;
    let range = |r: &Range<usize>| to(r.start)..to(r.end);
    fn walk(
        raw: &[RawBlock],
        idx: usize,
        parent: Option<usize>,
        out: &mut Vec<Block>,
        map: &mut HashMap<usize, usize>,
        conv: &dyn Fn(&Range<usize>) -> Range<usize>,
    ) -> usize {
        let r = &raw[idx];
        let me = out.len();
        map.insert(idx, me);
        out.push(Block {
            id: NodeId(0),
            kind: r.kind.clone(),
            parent,
            children: Vec::new(),
            range: conv(&(r.start..r.end.max(r.start))),
            marker: conv(&r.marker),
            lines: r.lines.iter().map(conv).collect(),
            aux: conv(&r.aux),
            closing: conv(&r.closing),
            revision: 0,
        });
        for &c in &r.children {
            if raw[c].removed {
                continue;
            }
            let ci = walk(raw, c, Some(me), out, map, conv);
            out[me].children.push(ci);
        }
        me
    }
    for &c in &raw[0].children {
        if raw[c].removed {
            continue;
        }
        let i = walk(raw, c, None, &mut blocks, &mut map, &range);
        roots.push(i);
    }
    let defs = output
        .link_defs
        .iter()
        .filter_map(|d| {
            map.get(&d.block)
                .map(|&b| (b, d.label.clone(), d.dest.clone(), d.title.clone()))
        })
        .collect();
    Converted {
        blocks,
        roots,
        defs,
    }
}

impl SyntaxTree {
    /// Parses `text` from scratch, assigning fresh IDs.
    #[must_use]
    pub fn parse(text: &str, opts: &ParseOptions, ids: &mut IdAllocator, revision: u64) -> Self {
        let output = BlockParser::parse(text, opts, true, &|_| false).0;
        let index = ScalarIndex::new(text);
        let conv = convert(&output, &index, 0);
        let mut tree = Self {
            blocks: conv.blocks,
            roots: conv.roots,
            index: HashMap::new(),
            link_defs: HashMap::new(),
            footnote_defs: HashMap::new(),
            len: sumi_text::scalar_len(text),
            revision,
        };
        for b in &mut tree.blocks {
            b.id = ids.allocate();
            b.revision = revision;
        }
        tree.rebuild_indexes(&conv.defs, text);
        tree
    }

    fn rebuild_indexes(&mut self, defs: &[(usize, String, String, String)], _text: &str) {
        self.index = self
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id, i))
            .collect();
        self.link_defs.clear();
        for (b, label, dest, title) in defs {
            let key = normalize_label(label);
            self.link_defs.entry(key).or_insert(LinkDefinition {
                dest: dest.clone(),
                title: title.clone(),
                node: self.blocks[*b].id,
            });
        }
        self.footnote_defs.clear();
    }

    /// Reparses after `change`, reusing the parse outside the minimal stable
    /// region and preserving node identity where content survives.
    #[must_use]
    pub fn reparse(
        &self,
        new_text: &str,
        change: TextChange,
        opts: &ParseOptions,
        ids: &mut IdAllocator,
        revision: u64,
    ) -> (Self, TreeDiff) {
        let new_len = sumi_text::scalar_len(new_text);
        let delta = change.delta();
        // First root to reparse: one before the root that contains the change.
        let containing = self
            .roots
            .iter()
            .rposition(|&r| self.blocks[r].range.start <= change.start)
            .unwrap_or(0);
        let first_root = containing.saturating_sub(1);
        let index = ScalarIndex::new(new_text);
        let region_start_scalar = if first_root == 0 {
            0
        } else {
            line_start_scalar(
                new_text,
                &index,
                self.blocks[self.roots[first_root]].range.start,
            )
        };
        let region_start_byte = index.to_byte(region_start_scalar);
        // Candidate resume points: line starts of old roots after the change.
        let mut resume: HashMap<usize, usize> = HashMap::new(); // byte (rel) -> root position
        for (pos, &r) in self.roots.iter().enumerate().skip(first_root) {
            let start = self.blocks[r].range.start;
            if start < change.old_end || start <= change.start {
                continue;
            }
            let new_scalar = (start as isize + delta) as usize;
            let line = line_start_scalar(new_text, &index, new_scalar);
            if line != new_scalar && first_char_is_not_space(new_text, &index, line, new_scalar) {
                continue;
            }
            let byte = index.to_byte(line);
            if byte >= region_start_byte {
                resume.insert(byte - region_start_byte, pos);
            }
        }
        let min_stop_byte = index
            .to_byte(change.new_end.min(new_len))
            .saturating_sub(region_start_byte);
        let sub = &new_text[region_start_byte..];
        let (output, stopped) = BlockParser::parse(sub, opts, region_start_byte == 0, &|line| {
            line > min_stop_byte && resume.contains_key(&line)
        });
        let sub_index = ScalarIndex::new(sub);
        let mut conv = convert(&output, &sub_index, region_start_scalar);
        let resume_root = stopped.and_then(|b| resume.get(&b).copied());

        // Old region roots (for identity matching).
        let old_region_end_root = resume_root.unwrap_or(self.roots.len());
        let old_region: Vec<usize> = self.roots[first_root..old_region_end_root].to_vec();

        // Assign IDs in the new region.
        let mut diff = TreeDiff::default();
        let mut used: HashSet<NodeId> = HashSet::new();
        let new_roots = conv.roots.clone();
        self.match_siblings(
            &new_roots,
            &old_region,
            &mut conv.blocks,
            change,
            ids,
            revision,
            new_text,
            &index,
            &mut used,
            &mut diff,
        );
        // Removed: old region nodes whose IDs were not reused.
        for &r in &old_region {
            self.collect_ids(r, &mut |id| {
                if !used.contains(&id) {
                    diff.removed.push(id);
                }
            });
        }

        // Assemble the new tree: prefix roots, region roots, shifted suffix roots.
        let mut blocks: Vec<Block> = Vec::with_capacity(self.blocks.len() + conv.blocks.len());
        let mut roots = Vec::with_capacity(self.roots.len());
        let mut defs: Vec<(usize, String, String, String)> = Vec::new();
        let old_defs: HashMap<NodeId, (&String, &LinkDefinition)> = self
            .link_defs
            .iter()
            .map(|(k, v)| (v.node, (k, v)))
            .collect();
        let copy_old = |root: usize, shift: isize, blocks: &mut Vec<Block>| -> usize {
            let base = blocks.len();
            let mut stack = vec![(root, None::<usize>)];
            // Pre-order copy with index remapping.
            let mut order: Vec<(usize, Option<usize>)> = Vec::new();
            while let Some((b, parent)) = stack.pop() {
                order.push((b, parent));
                let me = order.len() - 1;
                for &c in self.blocks[b].children.iter().rev() {
                    stack.push((c, Some(me)));
                }
            }
            for (b, parent) in &order {
                let mut nb = self.blocks[*b].clone();
                nb.parent = parent.map(|p| base + p);
                nb.children.clear();
                if shift != 0 {
                    shift_block(&mut nb, shift);
                }
                blocks.push(nb);
            }
            for (i, (_, parent)) in order.iter().enumerate() {
                if let Some(p) = parent {
                    blocks[base + p].children.push(base + i);
                }
            }
            base
        };
        for &r in &self.roots[..first_root] {
            let i = copy_old(r, 0, &mut blocks);
            roots.push(i);
        }
        let offset = blocks.len();
        let conv_len = conv.blocks.len();
        for mut b in conv.blocks.into_iter() {
            b.parent = b.parent.map(|p| p + offset);
            for c in &mut b.children {
                *c += offset;
            }
            blocks.push(b);
        }
        for r in &new_roots {
            roots.push(r + offset);
        }
        for (b, l, d, t) in conv.defs {
            defs.push((b + offset, l, d, t));
        }
        if let Some(resume_root) = resume_root {
            for &r in &self.roots[resume_root..] {
                let i = copy_old(r, delta, &mut blocks);
                roots.push(i);
            }
        }
        // Definitions in copied (prefix / suffix) blocks carry over unchanged.
        for (i, b) in blocks.iter().enumerate() {
            if i >= offset && i < offset + conv_len {
                continue;
            }
            if let Some((label, def)) = old_defs.get(&b.id) {
                defs.push((i, (*label).clone(), def.dest.clone(), def.title.clone()));
            }
        }
        // "First definition wins" follows document order.
        defs.sort_by_key(|d| blocks[d.0].range.start);
        let reparsed_end = blocks
            .get(offset + conv_len)
            .map_or(new_len, |b| b.range.start);
        diff.reparsed = region_start_scalar..reparsed_end;
        let mut tree = Self {
            blocks,
            roots,
            index: HashMap::new(),
            link_defs: HashMap::new(),
            footnote_defs: HashMap::new(),
            len: new_len,
            revision,
        };
        tree.rebuild_indexes(&defs, new_text);
        (tree, diff)
    }

    fn collect_ids(&self, idx: usize, f: &mut dyn FnMut(NodeId)) {
        f(self.blocks[idx].id);
        for &c in &self.blocks[idx].children {
            self.collect_ids(c, f);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn match_siblings(
        &self,
        new_list: &[usize],
        old_list: &[usize],
        blocks: &mut [Block],
        change: TextChange,
        ids: &mut IdAllocator,
        revision: u64,
        new_text: &str,
        index: &ScalarIndex<'_>,
        used: &mut HashSet<NodeId>,
        diff: &mut TreeDiff,
    ) {
        let mut assigned: Vec<Option<usize>> = vec![None; new_list.len()];
        for &o in old_list {
            let ob = &self.blocks[o];
            let mapped = change.map(ob.range.start);
            let target = new_list.iter().position(|&n| {
                let nb = &blocks[n];
                nb.range.start <= mapped
                    && mapped <= nb.range.end.max(nb.range.start)
                    && ob.kind.is_container() == nb.kind.is_container()
            });
            if let Some(t) = target {
                if assigned[t].is_none() {
                    assigned[t] = Some(o);
                }
            }
        }
        for (pos, &n) in new_list.iter().enumerate() {
            match assigned[pos] {
                Some(o) => {
                    let ob = &self.blocks[o];
                    used.insert(ob.id);
                    let mapped = change.map(ob.range.start)..change.map(ob.range.end);
                    let same_text = mapped.len() == ob.range.len()
                        && (ob.range.end <= change.start || ob.range.start >= change.old_end)
                        && blocks[n].range == mapped
                        && blocks[n].kind == ob.kind;
                    blocks[n].id = ob.id;
                    if same_text {
                        blocks[n].revision = ob.revision;
                    } else {
                        blocks[n].revision = revision;
                        diff.changed.push(ob.id);
                    }
                    let new_children = blocks[n].children.clone();
                    let old_children = ob.children.clone();
                    self.match_siblings(
                        &new_children,
                        &old_children,
                        blocks,
                        change,
                        ids,
                        revision,
                        new_text,
                        index,
                        used,
                        diff,
                    );
                }
                None => {
                    let id = ids.allocate();
                    blocks[n].id = id;
                    blocks[n].revision = revision;
                    diff.added.push(id);
                    let new_children = blocks[n].children.clone();
                    self.match_siblings(
                        &new_children,
                        &[],
                        blocks,
                        change,
                        ids,
                        revision,
                        new_text,
                        index,
                        used,
                        diff,
                    );
                }
            }
        }
    }

    // ----- queries -------------------------------------------------------------

    /// All blocks in pre-order.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Top-level block indices in document order.
    #[must_use]
    pub fn roots(&self) -> &[usize] {
        &self.roots
    }

    /// Block by index.
    #[must_use]
    pub fn block(&self, idx: usize) -> &Block {
        &self.blocks[idx]
    }

    /// Index of the block with `id`.
    #[must_use]
    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    /// Text length (scalars) of the parsed revision.
    #[must_use]
    pub fn text_len(&self) -> usize {
        self.len
    }

    /// Document revision this tree belongs to.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Link reference definitions keyed by normalized label (first definition wins).
    #[must_use]
    pub fn link_definitions(&self) -> &HashMap<String, LinkDefinition> {
        &self.link_defs
    }

    /// Resolves a reference label.
    #[must_use]
    pub fn resolve_link(&self, label: &str) -> Option<&LinkDefinition> {
        self.link_defs.get(&normalize_label(label))
    }

    /// Ancestor chain (outermost first) of the deepest block whose range
    /// contains `offset`. Boundary offsets belong to the block that ends there
    /// when no other block starts at that offset.
    #[must_use]
    pub fn path_at(&self, offset: usize) -> Vec<usize> {
        let mut path = Vec::new();
        let mut level: &[usize] = &self.roots;
        loop {
            let hit = level
                .iter()
                .copied()
                .find(|&i| {
                    let r = &self.blocks[i].range;
                    r.start <= offset && offset < r.end
                })
                .or_else(|| {
                    level.iter().copied().find(|&i| {
                        let r = &self.blocks[i].range;
                        r.start <= offset && offset <= r.end
                    })
                });
            match hit {
                Some(i) => {
                    path.push(i);
                    level = &self.blocks[i].children;
                }
                None => return path,
            }
        }
    }

    /// Deepest block containing `offset` (see [`Self::path_at`]).
    #[must_use]
    pub fn block_at(&self, offset: usize) -> Option<usize> {
        self.path_at(offset).last().copied()
    }

    /// Whether every node invariant holds (`docs/design/document.md#document-invariants`).
    #[must_use]
    pub fn check_invariants(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if !seen.insert(b.id) {
                return Err(format!("duplicate id {:?}", b.id));
            }
            if b.range.start > b.range.end || b.range.end > self.len {
                return Err(format!("block {i} range {:?} out of bounds", b.range));
            }
            for &c in &b.children {
                if self.blocks.get(c).and_then(|cb| cb.parent) != Some(i) {
                    return Err(format!("child {c} of {i} has inconsistent parent"));
                }
                if c <= i {
                    return Err(format!("child {c} precedes parent {i} (cycle)"));
                }
            }
            for l in &b.lines {
                if l.start > l.end || l.end > self.len {
                    return Err(format!("block {i} line {l:?} out of bounds"));
                }
            }
        }
        for &r in &self.roots {
            if self.blocks[r].parent.is_some() {
                return Err(format!("root {r} has a parent"));
            }
        }
        Ok(())
    }

    /// Kind of the block with `id`.
    #[must_use]
    pub fn kind_of(&self, id: NodeId) -> Option<&BlockKind> {
        self.index_of(id).map(|i| &self.blocks[i].kind)
    }
}

fn shift_block(b: &mut Block, delta: isize) {
    let s = |v: usize| (v as isize + delta) as usize;
    let r = |r: &Range<usize>| s(r.start)..s(r.end);
    b.range = r(&b.range);
    b.marker = r(&b.marker);
    b.aux = r(&b.aux);
    b.closing = r(&b.closing);
    for l in &mut b.lines {
        *l = r(l);
    }
}

fn line_start_scalar(text: &str, index: &ScalarIndex<'_>, scalar: usize) -> usize {
    let byte = index.to_byte(scalar);
    let line = text[..byte].rfind('\n').map_or(0, |i| i + 1);
    index.to_scalar(line)
}

fn first_char_is_not_space(text: &str, index: &ScalarIndex<'_>, line: usize, at: usize) -> bool {
    let (a, b) = (index.to_byte(line), index.to_byte(at));
    !text[a..b].chars().all(|c| c == ' ' || c == '\t')
}
