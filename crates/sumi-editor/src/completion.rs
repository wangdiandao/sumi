//! Emoji autocomplete (`docs/design/editing.md#autocomplete`).

use crate::editor::Editor;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;
use sumi_document::{Command, Document, EditRequest, Origin, Outcome, Selection, TextEdit};
use sumi_syntax::{EmojiMatch, InlineKind, InlineToken, search_emoji};

/// Candidates kept for one query.
const LIMIT: usize = 50;

/// Open completion list, bound to its trigger range and revision.
pub(crate) struct Completion {
    /// `:query`, from the colon to the caret.
    range: Range<usize>,
    revision: u64,
    matches: Vec<EmojiMatch>,
    selected: usize,
    scroll: ScrollHandle,
}

impl Completion {
    pub(crate) fn is_current(&self, doc: &Document) -> bool {
        self.revision == doc.revision()
    }
}

/// The `:query` ending at the caret, where Emoji are recognized.
fn trigger(doc: &Document) -> Option<(Range<usize>, String)> {
    let sel = doc.selection();
    if !sel.is_caret() || !doc.settings().parse.emoji {
        return None;
    }
    let text = doc.indexed();
    let start = text.line_start(sel.focus);
    let before = text.slice(start..sel.focus);
    let (head, query) = before.rsplit_once(':')?;
    if query.is_empty() || !query.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    // A time or ratio such as `10:30` is not a shortcode.
    if head.ends_with(|c: char| c.is_ascii_digit()) && query.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let tree = doc.tree();
    let leaf = tree.block_at(sel.focus)?;
    if !tree.block(leaf).kind.has_inline_content() {
        return None;
    }
    let index = sumi_text::ScalarIndex::new(doc.text());
    let tokens = sumi_syntax::block_inlines(tree, leaf, doc.text(), &index, &doc.settings().parse);
    let at = start + head.chars().count();
    (!is_literal(&tokens, at)).then(|| (at..sel.focus, query.to_owned()))
}

/// Whether `at` lies in code, a formula, HTML, a URL or a link target.
fn is_literal(tokens: &[InlineToken], at: usize) -> bool {
    tokens.iter().any(|t| {
        if at < t.raw.start || t.raw.end <= at {
            return false;
        }
        match t.kind {
            InlineKind::Text => false,
            InlineKind::Link { .. } | InlineKind::Image { .. } => {
                !t.content.contains(&at) || is_literal(&t.children, at)
            }
            _ if t.kind.is_atomic() => true,
            InlineKind::Code | InlineKind::Autolink { .. } | InlineKind::InlineHtml => true,
            _ => is_literal(&t.children, at),
        }
    })
}

impl Editor {
    /// Turns Emoji autocomplete on or off (Preferences, on by default).
    pub fn set_emoji_autocomplete(&mut self, on: bool) {
        self.emoji_autocomplete = on;
        if !on {
            self.completion = None;
        }
    }

    /// Shortcodes offered at the caret with the selected index, while the
    /// completion list is open.
    #[must_use]
    pub fn completions(&self) -> Option<(Vec<&'static str>, usize)> {
        let c = self.completion.as_ref()?;
        Some((c.matches.iter().map(|m| m.shortcode).collect(), c.selected))
    }

    /// Typing opens and updates the list, deleting updates it, everything
    /// else closes it.
    pub(crate) fn update_completion(&mut self, cmd: &Command, outcome: &Outcome) {
        let typed = matches!(cmd, Command::InsertText(_) | Command::CommitComposition(_));
        let deleted = matches!(cmd, Command::Backspace) && self.completion.is_some();
        self.completion = None;
        if !self.emoji_autocomplete
            || !matches!(outcome, Outcome::Committed(_))
            || !(typed || deleted)
        {
            return;
        }
        if let Some((range, query)) = trigger(self.document()) {
            let matches = search_emoji(&query, LIMIT);
            if !matches.is_empty() {
                self.completion = Some(Completion {
                    range,
                    revision: self.document().revision(),
                    matches,
                    selected: 0,
                    scroll: ScrollHandle::new(),
                });
            }
        }
    }

    /// Moves the selection in an open list; `false` when none is open.
    pub(crate) fn step_completion(&mut self, delta: isize, cx: &mut Context<'_, Self>) -> bool {
        let Some(c) = &mut self.completion else {
            return false;
        };
        let n = c.matches.len() as isize;
        c.selected = (c.selected as isize + delta).rem_euclid(n) as usize;
        c.scroll.scroll_to_item(c.selected);
        cx.notify();
        true
    }

    /// Closes an open list; `false` when none is open.
    pub(crate) fn close_completion(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let open = self.completion.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    /// Inserts the selected candidate; `false` when no list is open.
    pub(crate) fn confirm_completion(&mut self, cx: &mut Context<'_, Self>) -> bool {
        let Some(c) = self.completion.take() else {
            return false;
        };
        let caret = self.document().selection();
        // A stale candidate never replaces text at a new position.
        if c.revision != self.document().revision()
            || !caret.is_caret()
            || caret.focus != c.range.end
        {
            return false;
        }
        let text = format!(":{}:", c.matches[c.selected].shortcode);
        let after = c.range.start + text.chars().count();
        let request = EditRequest {
            base_revision: c.revision,
            edits: vec![TextEdit::new(c.range, text)],
            selection_after: Selection::caret(after),
            origin: Origin::Command,
            merge: None,
            replaces_document: false,
        };
        let _ = self.apply(request, cx);
        true
    }

    /// The list, drawn next to the caret by the editor element.
    pub(crate) fn render_completion(&self, cx: &mut Context<'_, Self>) -> Option<AnyElement> {
        let c = self.completion.as_ref()?;
        let theme = cx.theme();
        let accent = theme.accent;
        let rows = c.matches.iter().enumerate().map(|(i, m)| {
            div()
                .id(("emoji-completion", i))
                .flex()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .when(i == c.selected, |d| d.bg(accent))
                .hover(|s| s.bg(accent))
                .child(m.glyph)
                .child(format!(":{}:", m.shortcode))
                .on_click(cx.listener(move |e, _, _, cx| {
                    if let Some(c) = &mut e.completion {
                        c.selected = i;
                    }
                    e.confirm_completion(cx);
                }))
        });
        Some(
            div()
                .id("emoji-completions")
                .occlude()
                .w(rems(16.))
                .max_h(rems(14.))
                .overflow_y_scroll()
                .track_scroll(&c.scroll)
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .text_sm()
                .shadow_md()
                .children(rows)
                .into_any_element(),
        )
    }
}

/// Draws `popup` below the line at `caret`, or above it when there is no
/// room; it never covers that line.
pub(crate) fn place_popup(
    mut popup: AnyElement,
    caret: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let size = popup.layout_as_root(AvailableSpace::min_size(), window, cx);
    let view = window.viewport_size();
    let gap = px(4.);
    let below = caret.bottom() + gap;
    let fits_below = below + size.height <= view.height;
    let y = if fits_below || caret.top() < view.height - caret.bottom() {
        below
    } else {
        caret.top() - gap - size.height
    };
    let x = caret.left().min(view.width - size.width - gap).max(px(0.));
    window.defer_draw(popup, point(x, y), 1, None);
}
