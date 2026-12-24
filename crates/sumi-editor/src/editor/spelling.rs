//! Spell checking on the editing surfaces
//! (`docs/design/settings.md#spell-checking-dictionaries`): background
//! checks bound to the document identity, underlines, and the word the
//! context menu acts on.

use super::{Editor, Geometry};
use crate::model::ViewModel;
use crate::spell::{
    SpellCache, SpellConfig, SpellIdentity, SpellJob, SpellMark, SpellOutput, map_marks,
    replacement_edits,
};
use gpui_kit::base::text::editor_host::{Caret, LeafGeometry};
use gpui_kit::component::input::{
    Editor as CodeEditor, EditorState, TextDecoration, TextDecorationCollection,
    default_context_menu,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::*;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;
use sumi_document::prose::prose_at;
use sumi_document::{CommitEvent, Selection};
use sumi_spell::{CancelToken, word_at};

/// Delay of a check after the last edit (`docs/design/quality.md`, "Editing
/// and dedicated rendering"); every edit restarts it.
pub const SPELL_DELAY: Duration = Duration::from_millis(200);
/// Delay of the first check of a document and after a language change (the
/// initial auxiliary refresh).
const SPELL_FIRST_DELAY: Duration = Duration::from_millis(80);

/// Adds application items to the Source Code Mode context menu, above the
/// built-in ones.
pub type SourceMenu = Rc<dyn Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu>;

/// Display ranges per leaf, computed for one model and one set of marks.
struct Shown {
    model: Rc<ViewModel>,
    version: u64,
    typing: Option<usize>,
    ranges: Rc<Vec<(u64, Range<usize>)>>,
}

/// Spell checking state of an editor.
#[derive(Default)]
pub(super) struct Spelling {
    config: Option<SpellConfig>,
    generation: u64,
    marks: Vec<SpellMark>,
    /// Changes whenever `marks` does.
    version: u64,
    cache: SpellCache,
    cancel: CancelToken,
    task: Option<Task<()>>,
    shown: Option<Shown>,
    source_marks: Option<SourceMarks>,
    pub(super) source_menu: Option<SourceMenu>,
}

/// The word under the caret, as the spelling commands use it. It is valid
/// only for the revision it was taken from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellTarget {
    /// The word and where it is.
    pub mark: SpellMark,
    epoch: u64,
    revision: u64,
}

/// Underlines in the Source Code Mode editor. They are decorations: the
/// spell-checker interface of the kit is not drawn in code editors.
struct SourceMarks {
    underlines: TextDecorationCollection,
    /// Marks version, word being typed and color of what is shown.
    shown: Option<(u64, Option<usize>, Hsla)>,
    _cursor: Subscription,
}

impl Editor {
    /// Sets what spelling is checked with (`None` turns checking off) and
    /// checks the document again.
    pub fn set_spelling(&mut self, config: Option<SpellConfig>, cx: &mut Context<'_, Self>) {
        self.spelling.generation += 1;
        self.spelling.cache.clear();
        match &config {
            // Learned and ignored words lose their underline at once.
            Some(c) => {
                let checker = c.checker();
                self.spelling.marks.retain(|m| !checker.is_correct(&m.word));
            }
            None => self.spelling.marks.clear(),
        }
        self.spelling.config = config;
        self.spelling_marks_changed(cx);
        self.schedule_spelling(SPELL_FIRST_DELAY, cx);
    }

    /// The configuration in use.
    #[must_use]
    pub fn spelling(&self) -> Option<&SpellConfig> {
        self.spelling.config.as_ref()
    }

    /// Misspelled words of the last check, moved along with later edits.
    #[must_use]
    pub fn spelling_marks(&self) -> &[SpellMark] {
        &self.spelling.marks
    }

    /// Adds application items to the Source Code Mode context menu.
    pub fn set_source_menu(&mut self, menu: SourceMenu) {
        self.spelling.source_menu = Some(menu);
    }

    /// Checks again although the text did not change (dialect options).
    pub fn recheck_spelling(&mut self, cx: &mut Context<'_, Self>) {
        self.schedule_spelling(SPELL_FIRST_DELAY, cx);
    }

    /// Follows committed edits: marks move with the text, and a new check
    /// replaces the running one.
    pub(super) fn spelling_committed(
        &mut self,
        events: &[CommitEvent],
        cx: &mut Context<'_, Self>,
    ) {
        if self.spelling.config.is_none() {
            return;
        }
        for e in events {
            map_marks(&mut self.spelling.marks, &e.edits);
        }
        self.spelling_marks_changed(cx);
        self.schedule_spelling(SPELL_DELAY, cx);
    }

    /// The text was replaced outside the editor.
    pub(super) fn spelling_reset(&mut self, cx: &mut Context<'_, Self>) {
        self.spelling.marks.clear();
        self.spelling_marks_changed(cx);
        self.schedule_spelling(SPELL_FIRST_DELAY, cx);
    }

    fn schedule_spelling(&mut self, delay: Duration, cx: &mut Context<'_, Self>) {
        self.spelling.cancel.cancel();
        self.spelling.cancel = CancelToken::new();
        self.spelling.task = None;
        if self.spelling.config.is_none() {
            return;
        }
        self.spelling.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            // Half a composition is not text yet.
            while this
                .read_with(cx, |e, _| e.has_composition())
                .unwrap_or(false)
            {
                cx.background_executor().timer(SPELL_DELAY).await;
            }
            let Ok(Some(job)) = this.update(cx, |e, _| e.spelling_job()) else {
                return;
            };
            let output = cx
                .background_executor()
                .spawn(async move { job.run() })
                .await;
            if let Some(output) = output {
                this.update(cx, |e, cx| e.finish_spelling(output, cx)).ok();
            }
        }));
    }

    fn spelling_job(&mut self) -> Option<SpellJob> {
        let config = self.spelling.config.clone()?;
        Some(SpellJob::new(
            &self.doc,
            self.spelling.generation,
            config,
            self.spelling.cache.clone(),
            self.spelling.cancel.clone(),
        ))
    }

    /// Takes over a result if it still belongs to this document, epoch,
    /// revision and configuration.
    fn finish_spelling(&mut self, output: SpellOutput, cx: &mut Context<'_, Self>) {
        let current = SpellIdentity {
            document: self.doc.id(),
            epoch: self.doc.epoch(),
            revision: self.doc.revision(),
            generation: self.spelling.generation,
        };
        if output.identity != current {
            return;
        }
        self.spelling.cache = output.cache;
        if self.spelling.marks != output.marks {
            self.spelling.marks = output.marks;
            self.spelling_marks_changed(cx);
        }
    }

    fn spelling_marks_changed(&mut self, cx: &mut Context<'_, Self>) {
        self.spelling.version += 1;
        self.sync_source_spelling(cx);
        cx.notify();
    }

    /// Sets up the underlines of a new Source Code Mode editor.
    pub(super) fn source_spelling_opened(
        &mut self,
        state: &Entity<EditorState>,
        cx: &mut Context<'_, Self>,
    ) {
        let underlines = state.update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx));
        self.spelling.source_marks = Some(SourceMarks {
            underlines,
            shown: None,
            // The caret decides which word is still being typed.
            _cursor: cx.observe(state, |this, _, cx| this.sync_source_spelling(cx)),
        });
        self.sync_source_spelling(cx);
    }

    /// Shows the marks in the Source Code Mode editor.
    pub(super) fn sync_source_spelling(&mut self, cx: &mut Context<'_, Self>) {
        let Some((state, _)) = &self.source else {
            return;
        };
        let (cursor, len) = {
            let s = state.read(cx);
            let sel = s.selected_range();
            (sel.is_empty().then_some(sel.start), s.text().len())
        };
        let text = self.doc.indexed();
        if len != text.as_str().len() {
            // An edit is on its way into the document; decorations follow
            // it by themselves.
            return;
        }
        let marks = &self.spelling.marks;
        let typing = cursor.map(|c| text.to_scalar(c)).filter(|c| {
            let ix = marks.partition_point(|m| m.range().end < *c);
            marks.get(ix).is_some_and(|m| m.range().end == *c)
        });
        let color = self.style.error;
        let shown = Some((self.spelling.version, typing, color));
        let Some(source) = &mut self.spelling.source_marks else {
            return;
        };
        if source.shown == shown {
            return;
        }
        source.shown = shown;
        let style = HighlightStyle {
            underline: Some(underline(color)),
            ..HighlightStyle::default()
        };
        let decorations = marks
            .iter()
            .filter(|m| Some(m.range().end) != typing)
            .flat_map(|m| &m.parts)
            .map(|p| {
                let bytes = text.to_byte(p.range.start)..text.to_byte(p.range.end);
                TextDecoration::new(bytes, style)
            })
            .collect();
        let underlines = source.underlines.clone();
        underlines.set(decorations, cx);
    }

    /// Byte ranges underlined in Source Code Mode.
    #[must_use]
    pub fn source_underlines(&self, cx: &App) -> Vec<Range<usize>> {
        self.spelling
            .source_marks
            .as_ref()
            .filter(|_| self.source.is_some())
            .map(|s| s.underlines.get_ranges(cx))
            .unwrap_or_default()
    }

    /// Display ranges to underline: every mark but the word the caret is at
    /// the end of, which is still being typed.
    pub(super) fn spelling_ranges(
        &mut self,
        model: &Rc<ViewModel>,
    ) -> Rc<Vec<(u64, Range<usize>)>> {
        if self.spelling.marks.is_empty() {
            return Rc::default();
        }
        let sel = self.doc.selection();
        let typing = (sel.anchor == sel.focus).then_some(sel.focus);
        if let Some(s) = &self.spelling.shown
            && Rc::ptr_eq(&s.model, model)
            && s.version == self.spelling.version
            && s.typing == typing
        {
            return s.ranges.clone();
        }
        let parts: Vec<Range<usize>> = self
            .spelling
            .marks
            .iter()
            .filter(|m| Some(m.range().end) != typing)
            .flat_map(|m| m.parts.iter().map(|p| p.range.clone()))
            .collect();
        let ranges = Rc::new(model.ranges_in_leaves(&parts));
        self.spelling.shown = Some(Shown {
            model: model.clone(),
            version: self.spelling.version,
            typing,
            ranges: ranges.clone(),
        });
        ranges
    }

    /// The word at the caret (or the selected word) for the spelling items
    /// of the context menu; `None` outside prose or while checking is off.
    #[must_use]
    pub fn spell_target(&self, cx: &App) -> Option<SpellTarget> {
        let english = self.spelling.config.as_ref()?.dictionary.tag().is_english();
        let sel = match &self.source {
            Some((state, _)) => {
                let bytes = state.read(cx).selected_range();
                let text = self.doc.indexed();
                text.to_scalar(bytes.start)..text.to_scalar(bytes.end)
            }
            None => self.doc.selection().start()..self.doc.selection().end(),
        };
        let options = &self.doc.settings().parse;
        let block = prose_at(self.doc.tree(), self.doc.indexed(), options, sel.start)?;
        let (range, word) = word_at(&block.text, block.offset_of(sel.start)?, &[], english)?;
        let mark = SpellMark {
            word,
            parts: block.parts(&range),
        };
        // A selection reaching beyond the word is not about the word.
        (sel.end <= mark.range().end).then(|| SpellTarget {
            mark,
            epoch: self.doc.epoch(),
            revision: self.doc.revision(),
        })
    }

    /// Replaces the word of `target` as one undoable step; `false` when the
    /// document changed since or is read-only.
    pub fn correct_spelling(
        &mut self,
        target: &SpellTarget,
        replacement: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if self.doc.is_read_only()
            || (target.epoch, target.revision) != (self.doc.epoch(), self.doc.revision())
        {
            return false;
        }
        let edits = replacement_edits(&target.mark.parts, replacement);
        self.replace_ranges(edits, window, cx)
    }

    /// Right-click (`docs/design/interface.md#context-menu`): keeps a
    /// selection it lands in, otherwise moves the caret; the context menu is
    /// built afterwards.
    pub(super) fn on_right_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        self.end_composition(cx);
        let Some(pos) = self.hit(ev.position) else {
            return;
        };
        let sel = self.doc.selection();
        if sel.start() < sel.end() && (sel.start()..=sel.end()).contains(&pos) {
            return;
        }
        self.goal_x = None;
        self.set_selection(Selection::caret(pos), cx);
        // The click is on a visible position; nothing needs to scroll.
        self.autoscroll = false;
    }

    /// The code editor with the application's context menu items above its
    /// built-in ones.
    pub(super) fn source_editor(&self, state: &Entity<EditorState>) -> CodeEditor {
        let element = CodeEditor::new(state).h_full();
        let Some(items) = self.spelling.source_menu.clone() else {
            return element;
        };
        let state = state.downgrade();
        element.context_menu(move |menu, window, cx| {
            let menu = items(menu, window, cx);
            match state.upgrade() {
                Some(s) => default_context_menu(menu, s.read(cx).context_menu_capabilities()),
                None => menu,
            }
        })
    }
}

fn underline(color: Hsla) -> UnderlineStyle {
    UnderlineStyle {
        thickness: px(1.),
        color: Some(color),
        wavy: true,
    }
}

/// Paints wavy underlines below the display ranges.
pub(super) fn paint_underlines(
    ranges: &[(u64, Range<usize>)],
    geometry: &Geometry,
    color: Hsla,
    window: &mut Window,
) {
    if ranges.is_empty() {
        return;
    }
    let visible = window.content_mask().bounds;
    let geometry = geometry.borrow();
    let style = underline(color);
    for (key, range) in ranges {
        let Some(leaf) = geometry.get(key) else {
            continue;
        };
        if !leaf.bounds().intersects(&visible) {
            continue;
        }
        for (start, end) in word_lines(leaf, range.clone()) {
            if start.y > visible.bottom() || start.y + leaf.line_height() < visible.top() {
                continue;
            }
            // Below the text box, which is centered in the line box.
            let y = start.y + (leaf.line_height() + leaf.caret_height()) / 2. - px(2.);
            window.paint_underline(point(start.x, y), end - start.x, &style);
        }
    }
}

/// The visual lines of `range`: start position and right edge of each. A
/// word is on one line unless it is too long for it.
fn word_lines(leaf: &LeafGeometry, range: Range<usize>) -> Vec<(Point<Pixels>, Pixels)> {
    let from = |i| leaf.position_for_caret(Caret::new(i));
    let to = |i| leaf.position_for_caret(Caret::upstream(i));
    let (start, end) = (from(range.start), to(range.end));
    if start.y == end.y {
        return vec![(start, end.x)];
    }
    let mut out: Vec<(Point<Pixels>, Pixels)> = Vec::new();
    let mut at = range.start;
    while at < range.end {
        let p = from(at);
        // Display text is not at hand here; step to the next index that
        // moves the caret (indices inside a character do not).
        let mut next = at + 1;
        while next < range.end && to(next) == p {
            next += 1;
        }
        let q = to(next);
        match out.last_mut() {
            Some((s, right)) if s.y == p.y => *right = (*right).max(q.x),
            _ => out.push((p, if q.y == p.y { q.x } else { p.x })),
        }
        at = next;
    }
    out
}
