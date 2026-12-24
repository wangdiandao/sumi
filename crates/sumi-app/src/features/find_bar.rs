//! Document find and replace bar (`docs/design/workspace.md#document-find`,
//! `#search-execution`, `#replace`).
//!
//! The bar sits at the top of the content viewport. Matching follows the
//! `sumi-document` find contract; the editor supplies the searchable text of
//! its current surface (visible text in Live Preview, markup in Source Code
//! Mode) and maps matches back to document ranges. Queries run off the
//! editing thread; a newer query drops the older task (request identity),
//! and replacements are computed against a frozen revision.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use sumi_document::find::{FindError, FindQuery, MAX_HITS, find_in, replacements_in};
use sumi_document::{Selection, TextEdit};
use sumi_editor::search::SearchCorpus;
use sumi_editor::{Editor, EditorEvent};

/// Trailing debounce for typing in the query.
const DEBOUNCE: Duration = Duration::from_millis(50);

/// Emitted when the bar closes, so the window can drop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindBarEvent {
    /// Escape or the close button.
    Closed,
}

/// Find and replace bar state.
pub struct FindBar {
    editor: Entity<Editor>,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    replace_mode: bool,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    corpus: Option<Arc<SearchCorpus>>,
    matches: Rc<Vec<Range<usize>>>,
    truncated: bool,
    current: Option<usize>,
    status: Option<String>,
    /// The message row offers Undo (after Replace All).
    undoable: bool,
    /// Selection when the bar opened, restored by Escape.
    original: Selection,
    /// Select the nearest match once the running search finishes.
    select_after_search: bool,
    search: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FindBarEvent> for FindBar {}

impl FindBar {
    /// Creates the bar for `editor`; `replace` shows the replace row.
    pub fn new(
        editor: Entity<Editor>,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("find.find").to_string()));
        let replacement =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("find.replace").to_string()));
        let subs = vec![
            cx.subscribe_in(
                &query,
                window,
                |this, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => {
                        this.select_after_search = true;
                        this.schedule_search(DEBOUNCE, cx);
                    }
                    InputEvent::PressEnter { shift, .. } => this.step(!*shift, window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &replacement,
                window,
                |this, _, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.replace_current(window, cx);
                    }
                },
            ),
            cx.subscribe(&editor, |this, _, ev: &EditorEvent, cx| {
                if matches!(ev, EditorEvent::Edited | EditorEvent::ModeChanged(_)) {
                    this.schedule_search(DEBOUNCE, cx);
                }
            }),
        ];
        let original = editor.read(cx).selection();
        Self {
            editor,
            query,
            replacement,
            replace_mode: replace,
            case_sensitive: false,
            whole_word: false,
            regex: false,
            corpus: None,
            matches: Rc::default(),
            truncated: false,
            current: None,
            status: None,
            undoable: false,
            original,
            select_after_search: false,
            search: None,
            _subscriptions: subs,
        }
    }

    /// Shows or hides the replace row and focuses the query.
    pub fn show(&mut self, replace: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.replace_mode = self.replace_mode || replace;
        self.query.update(cx, |q, cx| q.select_all(window, cx));
        self.query.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn find_query(&self, cx: &App) -> FindQuery {
        FindQuery {
            pattern: self.query.read(cx).value().to_string(),
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
        }
    }

    fn schedule_search(&mut self, delay: Duration, cx: &mut Context<'_, Self>) {
        self.search = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(Some((corpus, query))) = this.update(cx, |this, cx| {
                let query = this.find_query(cx);
                if query.pattern.is_empty() {
                    this.clear_matches(cx);
                    return None;
                }
                Some((Arc::new(this.editor.read(cx).search_corpus()), query))
            }) else {
                return;
            };
            let snapshot = corpus.clone();
            let result = cx
                .background_spawn(async move {
                    find_in(snapshot.text(), &query)
                        .map(|(hits, truncated)| (snapshot.to_doc(&hits), truncated))
                })
                .await;
            this.update(cx, |this, cx| this.apply_result(corpus, result, cx))
                .ok();
        }));
    }

    fn apply_result(
        &mut self,
        corpus: Arc<SearchCorpus>,
        result: Result<(Vec<Range<usize>>, bool), FindError>,
        cx: &mut Context<'_, Self>,
    ) {
        match result {
            Ok((ranges, truncated)) => {
                let caret = self.editor.read(cx).selection().start();
                self.current = if ranges.is_empty() {
                    None
                } else {
                    Some(ranges.partition_point(|r| r.start < caret) % ranges.len())
                };
                self.matches = Rc::new(ranges);
                self.truncated = truncated;
                // Messages (replaced count, stale notice) stay until the
                // query itself changes.
                if self.select_after_search {
                    self.status = None;
                    self.undoable = false;
                }
                self.corpus = Some(corpus);
            }
            Err(err) => {
                self.clear_matches(cx);
                self.status = Some(error_text(&err));
            }
        }
        let highlights = self.matches.clone();
        self.editor
            .update(cx, |e, cx| e.set_find_highlights(highlights, cx));
        if std::mem::take(&mut self.select_after_search) {
            self.select_current(cx);
        }
        cx.notify();
    }

    fn clear_matches(&mut self, cx: &mut Context<'_, Self>) {
        self.matches = Rc::default();
        self.truncated = false;
        self.current = None;
        self.corpus = None;
        self.status = None;
        self.editor
            .update(cx, |e, cx| e.set_find_highlights(Rc::default(), cx));
        cx.notify();
    }

    fn select_current(&mut self, cx: &mut Context<'_, Self>) {
        let Some(r) = self.current.and_then(|i| self.matches.get(i)).cloned() else {
            return;
        };
        self.editor
            .update(cx, |e, cx| e.select(Selection::range(r.start, r.end), cx));
    }

    /// Next (`forward`) or previous match: Enter / F3, Shift+Enter / Shift+F3.
    pub fn step(&mut self, forward: bool, _: &mut Window, cx: &mut Context<'_, Self>) {
        let n = self.matches.len();
        if n == 0 {
            return;
        }
        self.current = Some(match self.current {
            None => 0,
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
        });
        self.select_current(cx);
        cx.notify();
    }

    /// The frozen corpus, or `None` (with a "search again" status) when the
    /// document changed since the matches were computed.
    fn fresh_corpus(&mut self, cx: &mut Context<'_, Self>) -> Option<Arc<SearchCorpus>> {
        let corpus = self.corpus.clone()?;
        if self.editor.read(cx).document().revision() != corpus.revision() {
            self.status = Some(error_text(&FindError::Stale));
            self.schedule_search(Duration::ZERO, cx);
            cx.notify();
            return None;
        }
        Some(corpus)
    }

    /// Replaces the current match, then moves to the next one.
    fn replace_current(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(corpus) = self.fresh_corpus(cx) else {
            return;
        };
        let Some(target) = self.current.and_then(|i| self.matches.get(i)).cloned() else {
            return;
        };
        let template = self.replacement.read(cx).value().to_string();
        let edits = match replacements_in(corpus.text(), &self.find_query(cx), &template) {
            Ok(reps) => {
                let ranges: Vec<Range<usize>> = reps.iter().map(|(r, _)| r.clone()).collect();
                corpus
                    .to_doc(&ranges)
                    .into_iter()
                    .zip(reps)
                    .find(|(doc, _)| *doc == target)
                    .map(|(doc, (_, text))| vec![TextEdit::new(doc, text)])
            }
            Err(err) => {
                self.status = Some(error_text(&err));
                cx.notify();
                return;
            }
        };
        if let Some(edits) = edits {
            self.select_after_search = true;
            self.editor
                .update(cx, |e, cx| e.replace_ranges(edits, window, cx));
        }
    }

    /// Replace All: every match of the frozen revision (never only the
    /// displayed ones), applied as one transaction.
    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(corpus) = self.fresh_corpus(cx) else {
            return;
        };
        let query = self.find_query(cx);
        let template = self.replacement.read(cx).value().to_string();
        self.search = Some(cx.spawn_in(window, async move |this, cx| {
            let snapshot = corpus.clone();
            let result = cx
                .background_spawn(async move {
                    replacements_in(snapshot.text(), &query, &template).map(|reps| {
                        let ranges: Vec<Range<usize>> =
                            reps.iter().map(|(r, _)| r.clone()).collect();
                        snapshot
                            .to_doc(&ranges)
                            .into_iter()
                            .zip(reps)
                            .map(|(doc, (_, text))| TextEdit::new(doc, text))
                            .collect::<Vec<_>>()
                    })
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let edits = match result {
                    Ok(edits) => edits,
                    Err(err) => {
                        this.status = Some(error_text(&err));
                        cx.notify();
                        return;
                    }
                };
                if this.editor.read(cx).document().revision() != corpus.revision() {
                    // Changed while computing: match again and ask again.
                    this.status = Some(error_text(&FindError::Stale));
                    this.schedule_search(Duration::ZERO, cx);
                    cx.notify();
                    return;
                }
                let count = edits.len();
                if count > 0 {
                    this.editor
                        .update(cx, |e, cx| e.replace_ranges(edits, window, cx));
                }
                this.status = Some(t!("find.replaced", count = count).to_string());
                this.undoable = count > 0;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Closes the bar and restores the selection it opened with.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.search = None;
        let original = self.original;
        self.editor.update(cx, |e, cx| {
            e.set_find_highlights(Rc::default(), cx);
            e.select(original, cx);
            e.focus(window, cx);
        });
        cx.emit(FindBarEvent::Closed);
    }

    fn count_label(&self, cx: &App) -> String {
        if self.query.read(cx).value().is_empty() {
            return String::new();
        }
        let total = if self.truncated {
            format!("{MAX_HITS}+")
        } else {
            self.matches.len().to_string()
        };
        match self.current {
            Some(i) => t!("find.count", current = i + 1, total = total).to_string(),
            None => t!("find.none").to_string(),
        }
    }
}

fn error_text(err: &FindError) -> String {
    match err {
        FindError::InvalidPattern(detail) => {
            t!("find.invalid_pattern", detail = detail).to_string()
        }
        FindError::Timeout => t!("find.timeout").to_string(),
        FindError::InvalidGroup(name) => t!("find.invalid_group", name = name).to_string(),
        FindError::Stale => t!("find.stale").to_string(),
    }
}

fn toggle(id: &'static str, label: &'static str, tip: String, on: bool) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .label(label)
        .toggled(on)
        .tooltip(tip)
}

impl FindBar {
    fn set_mode(&mut self, replace: bool, cx: &mut Context<'_, Self>) {
        self.replace_mode = replace;
        cx.notify();
    }

    fn undo_replace(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |e, cx| e.undo(window, cx));
        self.undoable = false;
        self.status = None;
        cx.notify();
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let mode_label = if self.replace_mode {
            t!("cmd.edit.replace").to_string()
        } else {
            t!("cmd.edit.find").to_string()
        };
        let replace_mode = self.replace_mode;
        // Mode drop-down (Find / Replace).
        let mode = Button::new("find-mode")
            .ghost()
            .xsmall()
            .label(mode_label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let (find, replace) = (this.clone(), this.clone());
                menu.item(
                    PopupMenuItem::new(t!("cmd.edit.find").to_string())
                        .checked(!replace_mode)
                        .on_click(move |_, _, cx| {
                            find.update(cx, |b, cx| b.set_mode(false, cx)).ok();
                        }),
                )
                .item(
                    PopupMenuItem::new(t!("cmd.edit.replace").to_string())
                        .checked(replace_mode)
                        .on_click(move |_, _, cx| {
                            replace.update(cx, |b, cx| b.set_mode(true, cx)).ok();
                        }),
                )
            });
        // Query input with the three embedded toggles.
        let toggles = h_flex()
            .gap_0p5()
            .child(
                toggle("find-regex", ".*", t!("find.regex").to_string(), self.regex).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.regex = !this.regex;
                        this.schedule_search(Duration::ZERO, cx);
                    }),
                ),
            )
            .child(
                toggle(
                    "find-case",
                    "Aa",
                    t!("find.case").to_string(),
                    self.case_sensitive,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.case_sensitive = !this.case_sensitive;
                    this.schedule_search(Duration::ZERO, cx);
                })),
            )
            .child(
                toggle(
                    "find-word",
                    "W",
                    t!("find.word").to_string(),
                    self.whole_word,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.whole_word = !this.whole_word;
                    this.schedule_search(Duration::ZERO, cx);
                })),
            );
        let find_row = h_flex()
            .gap_1()
            .child(mode)
            .child(
                div()
                    .flex_1()
                    .child(Input::new(&self.query).small().suffix(toggles)),
            )
            .child(
                Button::new("find-prev")
                    .ghost()
                    .xsmall()
                    .label("↑")
                    .tooltip(t!("cmd.edit.find_previous").to_string())
                    .on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
            )
            .child(
                Button::new("find-next")
                    .ghost()
                    .xsmall()
                    .label("↓")
                    .tooltip(t!("cmd.edit.find_next").to_string())
                    .on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
            )
            .child(
                div()
                    .id("find-count")
                    .min_w(crate::theme::ui_px(96.))
                    .text_xs()
                    .child(self.count_label(cx)),
            );
        let mut bar = v_flex()
            .id("find-bar")
            .key_context("FindBar")
            .w_full()
            .px_2()
            .py_1()
            .gap_1()
            .bg(cx.theme().background)
            .border_b_1()
            .border_color(cx.theme().border)
            .shadow_sm()
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.close(window, cx)))
            .child(find_row);
        if self.replace_mode {
            bar = bar.child(
                h_flex()
                    .gap_1()
                    .child(div().flex_1().child(Input::new(&self.replacement).small()))
                    .child(
                        Button::new("replace-all")
                            .xsmall()
                            .label(t!("find.replace_all").to_string())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.replace_all(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("replace-one")
                            .xsmall()
                            .label(t!("find.replace_one").to_string())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.replace_current(window, cx)),
                            ),
                    ),
            );
        }
        if let Some(status) = &self.status {
            let mut row = h_flex()
                .id("find-message")
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(status.clone()),
                )
                .child(
                    Button::new("find-close")
                        .ghost()
                        .xsmall()
                        .label(t!("find.close_bar").to_string())
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                );
            if self.undoable {
                row = row.child(
                    Button::new("find-undo")
                        .ghost()
                        .xsmall()
                        .label(t!("cmd.edit.undo").to_string())
                        .on_click(cx.listener(|this, _, window, cx| this.undo_replace(window, cx))),
                );
            }
            bar = bar.child(row);
        }
        bar
    }
}
