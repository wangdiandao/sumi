//! Workspace content search, the sidebar's Search page
//! (`docs/design/workspace.md#workspace-content-search`,
//! `docs/design/interface.md#sidebar`): Enter runs the query over the
//! workspace in the background; results are grouped by file with hit
//! counts; clicking a line opens the file and selects the match.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use std::ops::Range;
use std::path::{Path, PathBuf};
use sumi_workspace::{
    CancelToken, FileMatches, SearchError, SearchLimits, SearchQuery, SearchSummary,
    is_markdown_path, search_workspace,
};

/// A result was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMatch {
    /// File.
    pub path: PathBuf,
    /// Document scalar range of the match.
    pub range: Range<usize>,
}

/// Search page state.
pub struct WorkspaceSearch {
    input: Entity<InputState>,
    root: Option<PathBuf>,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    results: Vec<FileMatches>,
    summary: Option<SearchSummary>,
    error: Option<String>,
    running: Option<(Task<()>, CancelToken)>,
    _subscription: Subscription,
}

impl EventEmitter<OpenMatch> for WorkspaceSearch {}

type Outcome = Result<(Vec<FileMatches>, SearchSummary), SearchError>;

impl WorkspaceSearch {
    /// Creates the page.
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("search.placeholder").to_string())
        });
        let subscription = cx.subscribe(&input, |this, _, ev: &InputEvent, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.run(cx);
            }
        });
        Self {
            input,
            root: None,
            case_sensitive: false,
            whole_word: false,
            regex: false,
            results: Vec::new(),
            summary: None,
            error: None,
            running: None,
            _subscription: subscription,
        }
    }

    /// Sets the workspace folder searched.
    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<'_, Self>) {
        if self.root != root {
            self.root = root;
            self.cancel();
            self.results.clear();
            self.summary = None;
            cx.notify();
        }
    }

    /// Focus handle of the query input.
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    fn cancel(&mut self) {
        if let Some((_, token)) = self.running.take() {
            token.cancel();
        }
    }

    /// Runs the query (Enter); a newer query cancels the running one.
    fn run(&mut self, cx: &mut Context<'_, Self>) {
        self.cancel();
        let Some(root) = self.root.clone() else {
            return;
        };
        let query = SearchQuery {
            pattern: self.input.read(cx).value().to_string(),
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
        };
        if query.pattern.is_empty() {
            self.results.clear();
            self.summary = None;
            self.error = None;
            cx.notify();
            return;
        }
        let token = CancelToken::new();
        let bg_token = token.clone();
        let task = cx.spawn(async move |this, cx| {
            let outcome: Outcome = cx
                .background_spawn(async move {
                    let mut found = Vec::new();
                    let filter = |p: &Path| is_markdown_path(p);
                    search_workspace(
                        &root,
                        &query,
                        &SearchLimits::default(),
                        &filter,
                        &bg_token,
                        &mut |m| found.push(m),
                    )
                    .map(|summary| (found, summary))
                })
                .await;
            this.update(cx, |this, cx| this.finish(outcome, cx)).ok();
        });
        self.running = Some((task, token));
        self.error = None;
        cx.notify();
    }

    fn finish(&mut self, outcome: Outcome, cx: &mut Context<'_, Self>) {
        self.running = None;
        match outcome {
            Ok((results, summary)) => {
                self.results = results;
                self.summary = Some(summary);
            }
            Err(SearchError::Cancelled) => return,
            Err(err) => {
                self.results.clear();
                self.summary = None;
                self.error = Some(match err {
                    SearchError::InvalidPattern(detail) => {
                        t!("find.invalid_pattern", detail = detail).to_string()
                    }
                    SearchError::Timeout { .. } => t!("find.timeout").to_string(),
                    SearchError::Cancelled => String::new(),
                });
            }
        }
        cx.notify();
    }

    fn toggle(&self, id: &'static str, label: &'static str, tip: String, on: bool) -> Button {
        Button::new(id)
            .ghost()
            .xsmall()
            .label(label)
            .toggled(on)
            .tooltip(tip)
    }
}

impl Render for WorkspaceSearch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().accent;
        let toggles = h_flex()
            .gap_0p5()
            .child(
                self.toggle("ws-regex", ".*", t!("find.regex").to_string(), self.regex)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.regex = !this.regex;
                        cx.notify();
                    })),
            )
            .child(
                self.toggle(
                    "ws-case",
                    "Aa",
                    t!("find.case").to_string(),
                    self.case_sensitive,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.case_sensitive = !this.case_sensitive;
                    cx.notify();
                })),
            )
            .child(
                self.toggle("ws-word", "W", t!("find.word").to_string(), self.whole_word)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.whole_word = !this.whole_word;
                        cx.notify();
                    })),
            );
        let mut list = v_flex().id("ws-results").flex_1().overflow_y_scroll();
        for (fi, file) in self.results.iter().enumerate() {
            let hits: usize = file.lines.iter().map(|l| l.ranges.len()).sum();
            list = list.child(
                h_flex()
                    .px_2()
                    .pt_2()
                    .gap_1()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .child(div().truncate().child(file.relative.display().to_string()))
                    .child(div().text_xs().text_color(muted).child(hits.to_string())),
            );
            for (li, line) in file.lines.iter().enumerate() {
                let Some(range) = line.ranges.first().cloned() else {
                    continue;
                };
                let path = file.path.clone();
                list = list.child(
                    div()
                        .id(("ws-line", fi * 10_000 + li))
                        .pl_4()
                        .pr_2()
                        .py_0p5()
                        .text_xs()
                        .truncate()
                        .cursor_pointer()
                        .hover(|s| s.bg(accent))
                        .child(format!("{}: {}", line.line + 1, line.text.trim()))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(OpenMatch {
                                path: path.clone(),
                                range: range.clone(),
                            });
                        })),
                );
            }
        }
        let status = if self.root.is_none() {
            Some(t!("search.no_folder").to_string())
        } else if self.running.is_some() {
            Some(t!("search.searching").to_string())
        } else if let Some(err) = &self.error {
            Some(err.clone())
        } else {
            self.summary.as_ref().map(|s| {
                t!(
                    "search.summary",
                    files = s.files_with_matches,
                    searched = s.files_searched
                )
                .to_string()
            })
        };
        v_flex()
            .id("workspace-search")
            .size_full()
            .gap_1()
            .child(
                div()
                    .px_2()
                    .child(Input::new(&self.input).small().suffix(toggles)),
            )
            .children(status.map(|s| div().px_2().text_xs().text_color(muted).child(s)))
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::WorkspaceSearch;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn enter_searches_the_workspace_and_groups_by_file(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.md"), "# A\n\nThe quick fox.\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "fox and fox\nnone\n").unwrap();
        std::fs::write(dir.path().join("sub").join("c.md"), "no match\n").unwrap();
        // Not a supported text file (txt is, per the file-type list).
        std::fs::write(dir.path().join("data.json"), "\"fox outside Markdown\"\n").unwrap();
        cx.update(gpui_kit::init);
        let (search, vcx) = cx.add_window_view(WorkspaceSearch::new);
        let root = dir.path().to_path_buf();
        vcx.update(|window, cx| {
            search.update(cx, |s, cx| {
                s.set_root(Some(root), cx);
                s.input.update(cx, |i, cx| i.set_value("fox", window, cx));
                s.run(cx);
            });
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            let s = search.read(cx);
            let mut files: Vec<String> = s
                .results
                .iter()
                .map(|f| f.relative.display().to_string())
                .collect();
            files.sort();
            assert_eq!(files, ["a.md", "b.md"], "only Markdown files, only matches");
            let b = s
                .results
                .iter()
                .find(|f| f.relative.ends_with("b.md"))
                .unwrap();
            assert_eq!(b.lines[0].ranges, [0..3, 8..11]);
            assert_eq!(s.summary.as_ref().unwrap().files_with_matches, 2);
        });
    }
}
