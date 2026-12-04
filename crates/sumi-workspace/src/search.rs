//! Workspace content search
//! (`docs/design/workspace.md#workspace-content-search`).
//!
//! Stack adaptation A11: the traversal uses `ignore` and the line-oriented
//! search uses `grep-searcher`, driven by a `grep-matcher` implementation that
//! wraps `fancy-regex`, so the query follows the same
//! regular-expression contract
//! as document find (`docs/design/workspace.md#regular-expression-contract`):
//!
//! - literal text, case sensitivity, whole word and regular expression, with
//!   whole-word boundaries made of Unicode letters, digits and connectors;
//! - each zero-length match advances by at least one Unicode scalar and is
//!   reported once;
//! - regex work is bounded by the engine backtrack limit and a compute budget;
//!   running out is an explicit [`SearchError::Timeout`], never a silent
//!   literal fallback.
//!
//! Search rules: files and folders whose names start with a dot are skipped,
//! files above [`MAX_SEARCH_FILE_BYTES`] are skipped and reported, at most
//! [`MAX_MATCHES_PER_FILE`] matches are returned per file, and file-name
//! matches supplement the content matches. Files are decoded and
//! LF-normalized exactly as the editor opens them (`sumi-text`), so the
//! reported line numbers and scalar ranges locate the same text in the opened
//! document. Matching is line-oriented, as in ripgrep.

use crate::request::CancelToken;
use fancy_regex::{Regex, RegexBuilder};
use grep_matcher::{Match, Matcher, NoCaptures};
use grep_searcher::{BinaryDetection, SearcherBuilder, Sink, SinkMatch};
use std::cell::Cell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Files larger than this are not searched (about 2 MB).
pub const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// Matches returned per file (about 20).
pub const MAX_MATCHES_PER_FILE: usize = 20;
/// Regex compute budget of one query against one file.
pub const SEARCH_REGEX_BUDGET: Duration = Duration::from_millis(500);
/// Backtrack limit of the regex engine.
const BACKTRACK_LIMIT: usize = 1_000_000;

/// A workspace search query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchQuery {
    /// Pattern (literal text or regex).
    pub pattern: String,
    /// Case sensitive (default off).
    pub case_sensitive: bool,
    /// Whole word (default off).
    pub whole_word: bool,
    /// Regular expression (default off).
    pub regex: bool,
}

/// Resource limits of one search (`docs/design/quality.md#resource-budgets`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLimits {
    /// Larger files are skipped and reported.
    pub max_file_bytes: u64,
    /// Matches returned per file.
    pub max_matches_per_file: usize,
    /// Regex compute budget per file.
    pub regex_budget: Duration,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: MAX_SEARCH_FILE_BYTES,
            max_matches_per_file: MAX_MATCHES_PER_FILE,
            regex_budget: SEARCH_REGEX_BUDGET,
        }
    }
}

/// Search failure; the whole search stops.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SearchError {
    /// The pattern does not compile.
    #[error("invalid pattern: {0}")]
    InvalidPattern(String),
    /// The regex exceeded its time or backtracking budget on `path`.
    #[error("search exceeded its budget in {}", path.display())]
    Timeout {
        /// File being searched when the budget ran out.
        path: PathBuf,
    },
    /// The search was cancelled.
    #[error("search cancelled")]
    Cancelled,
}

impl SearchError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPattern(_) => "search.invalid_pattern",
            Self::Timeout { .. } => "search.timeout",
            Self::Cancelled => "search.cancelled",
        }
    }
}

/// One matching line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// Zero-based line index in the LF-normalized text.
    pub line: usize,
    /// Line text without its line break.
    pub text: String,
    /// Match ranges in scalar offsets within [`LineMatch::text`].
    pub columns: Vec<Range<usize>>,
    /// The same ranges in scalar offsets of the whole document text.
    pub ranges: Vec<Range<usize>>,
}

/// Results of one file, delivered as soon as the file is searched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    /// Absolute path of the file.
    pub path: PathBuf,
    /// Path relative to the search root.
    pub relative: PathBuf,
    /// Match ranges in scalar offsets within the file name (empty when the
    /// name does not match).
    pub name_matches: Vec<Range<usize>>,
    /// Matching lines in document order.
    pub lines: Vec<LineMatch>,
    /// More content matches exist than returned.
    pub truncated: bool,
}

/// Why a file was not searched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Larger than [`SearchLimits::max_file_bytes`].
    TooLarge {
        /// File size in bytes.
        bytes: u64,
    },
    /// Contains NUL characters after decoding.
    Binary,
    /// Could not be read.
    Unreadable(String),
}

/// A file that was not searched, with the reason to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedFile {
    /// Absolute path of the file.
    pub path: PathBuf,
    /// Reason.
    pub reason: SkipReason,
}

/// Totals of a finished search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchSummary {
    /// Files whose content was searched.
    pub files_searched: usize,
    /// Files delivered to the result callback.
    pub files_with_matches: usize,
    /// Files skipped by the resource budgets, with their reasons.
    pub skipped: Vec<SkippedFile>,
}

/// Compiles the query exactly like document find.
fn compile(q: &SearchQuery) -> Result<Regex, SearchError> {
    let core = if q.regex {
        q.pattern.clone()
    } else {
        fancy_regex::escape(&q.pattern).into_owned()
    };
    let core = if q.whole_word {
        format!(r"(?<![\p{{L}}\p{{N}}\p{{Pc}}])(?:{core})(?![\p{{L}}\p{{N}}\p{{Pc}}])")
    } else {
        core
    };
    let pattern = if q.case_sensitive {
        core
    } else {
        format!("(?i:{core})")
    };
    RegexBuilder::new(&pattern)
        .backtrack_limit(BACKTRACK_LIMIT)
        .build()
        .map_err(|e| SearchError::InvalidPattern(e.to_string()))
}

/// Why matching stopped early inside one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Abort {
    Timeout,
    Cancelled,
}

/// Budget and cancellation state of one file search.
struct Guard<'a> {
    cancel: &'a CancelToken,
    deadline: Instant,
    abort: Cell<Option<Abort>>,
}

impl Guard<'_> {
    fn check(&self) -> Result<(), Abort> {
        let abort = if self.cancel.is_cancelled() {
            Some(Abort::Cancelled)
        } else if Instant::now() > self.deadline {
            Some(Abort::Timeout)
        } else {
            self.abort.get()
        };
        match abort {
            Some(a) => {
                self.abort.set(Some(a));
                Err(a)
            }
            None => Ok(()),
        }
    }

    fn fail(&self, abort: Abort) -> Abort {
        self.abort.set(Some(abort));
        abort
    }
}

/// Collects match ranges (byte offsets) of `text`, following the
/// zero-length rules of the regex contract. Stops after `limit` + 1 matches.
fn line_matches(
    re: &Regex,
    text: &str,
    limit: usize,
    guard: &Guard<'_>,
) -> Result<Vec<Range<usize>>, Abort> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut last_empty_at: Option<usize> = None;
    while pos <= text.len() && out.len() <= limit {
        guard.check()?;
        let m = match re.find_from_pos(text, pos) {
            Ok(Some(m)) => m,
            Ok(None) => break,
            Err(_) => return Err(guard.fail(Abort::Timeout)),
        };
        let (s, e) = (m.start(), m.end());
        if s == e {
            if last_empty_at != Some(s) {
                out.push(s..e);
                last_empty_at = Some(s);
            }
            match text[e..].chars().next() {
                Some(c) => pos = e + c.len_utf8(),
                None => break,
            }
        } else {
            out.push(s..e);
            pos = e;
            last_empty_at = Some(e);
        }
    }
    Ok(out)
}

/// `grep-matcher` adapter over `fancy-regex` (A11).
struct FancyMatcher<'a> {
    re: &'a Regex,
    guard: &'a Guard<'a>,
}

#[derive(Debug)]
struct MatcherAbort;

impl std::fmt::Display for MatcherAbort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("search aborted")
    }
}

impl Matcher for FancyMatcher<'_> {
    type Captures = NoCaptures;
    type Error = MatcherAbort;

    fn find_at(&self, haystack: &[u8], at: usize) -> Result<Option<Match>, MatcherAbort> {
        self.guard.check().map_err(|_| MatcherAbort)?;
        let haystack = haystack.strip_suffix(b"\n").unwrap_or(haystack);
        // Searched text is decoded UTF-8 split at '\n', so lines are valid.
        let Ok(text) = std::str::from_utf8(haystack) else {
            return Ok(None);
        };
        if at > text.len() || !text.is_char_boundary(at) {
            return Ok(None);
        }
        match self.re.find_from_pos(text, at) {
            Ok(m) => Ok(m.map(|m| Match::new(m.start(), m.end()))),
            Err(_) => {
                self.guard.fail(Abort::Timeout);
                Err(MatcherAbort)
            }
        }
    }

    fn new_captures(&self) -> Result<NoCaptures, MatcherAbort> {
        Ok(NoCaptures::new())
    }
}

/// Monotonic byte → scalar converter over the whole text.
struct Scalars<'a> {
    text: &'a str,
    byte: usize,
    scalar: usize,
}

impl Scalars<'_> {
    fn at(&mut self, byte: usize) -> usize {
        if byte < self.byte {
            self.byte = 0;
            self.scalar = 0;
        }
        self.scalar += self.text[self.byte..byte].chars().count();
        self.byte = byte;
        self.scalar
    }
}

/// Sink collecting matching lines of one file.
struct Collector<'a> {
    re: &'a Regex,
    guard: &'a Guard<'a>,
    scalars: Scalars<'a>,
    limit: usize,
    found: usize,
    lines: Vec<LineMatch>,
    truncated: bool,
}

impl Collector<'_> {
    fn line(&mut self, line: usize, start: usize, bytes: &[u8]) -> Result<bool, Abort> {
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Ok(true);
        };
        let room = self.limit - self.found;
        let mut found = line_matches(self.re, text, room, self.guard)?;
        if found.is_empty() {
            return Ok(true);
        }
        if room == 0 || found.len() > room {
            self.truncated = true;
            found.truncate(room);
        }
        if !found.is_empty() {
            let mut columns = Vec::with_capacity(found.len());
            let mut ranges = Vec::with_capacity(found.len());
            let mut line_chars = Scalars {
                text,
                byte: 0,
                scalar: 0,
            };
            for r in &found {
                let (cs, ce) = (line_chars.at(r.start), line_chars.at(r.end));
                columns.push(cs..ce);
                let s = self.scalars.at(start + r.start);
                let e = self.scalars.at(start + r.end);
                ranges.push(s..e);
            }
            self.found += found.len();
            self.lines.push(LineMatch {
                line,
                text: text.to_owned(),
                columns,
                ranges,
            });
        }
        Ok(!self.truncated)
    }
}

impl Sink for Collector<'_> {
    type Error = std::io::Error;

    fn matched(
        &mut self,
        _searcher: &grep_searcher::Searcher,
        mat: &SinkMatch<'_>,
    ) -> Result<bool, std::io::Error> {
        let first = mat.line_number().map_or(0, |n| {
            usize::try_from(n).unwrap_or(usize::MAX).saturating_sub(1)
        });
        let mut start = usize::try_from(mat.absolute_byte_offset()).unwrap_or(usize::MAX);
        for (i, line) in mat.bytes().split_inclusive(|&b| b == b'\n').enumerate() {
            match self.line(first + i, start, line) {
                Ok(true) => start += line.len(),
                Ok(false) => return Ok(false),
                Err(_) => return Err(std::io::Error::other("search aborted")),
            }
        }
        Ok(true)
    }
}

/// Content matches of one decoded, LF-normalized text.
struct TextMatches {
    lines: Vec<LineMatch>,
    truncated: bool,
}

fn search_text(
    re: &Regex,
    text: &str,
    limits: &SearchLimits,
    cancel: &CancelToken,
) -> Result<TextMatches, Abort> {
    let guard = Guard {
        cancel,
        deadline: Instant::now() + limits.regex_budget,
        abort: Cell::new(None),
    };
    let matcher = FancyMatcher { re, guard: &guard };
    let mut collector = Collector {
        re,
        guard: &guard,
        scalars: Scalars {
            text,
            byte: 0,
            scalar: 0,
        },
        limit: limits.max_matches_per_file,
        found: 0,
        lines: Vec::new(),
        truncated: false,
    };
    let mut searcher = SearcherBuilder::new()
        .line_number(true)
        .binary_detection(BinaryDetection::none())
        .bom_sniffing(false)
        .build();
    let result = searcher.search_slice(&matcher, text.as_bytes(), &mut collector);
    if let Some(abort) = guard.abort.get() {
        return Err(abort);
    }
    if result.is_err() {
        // Only the guard makes the slice search fail.
        return Err(Abort::Timeout);
    }
    Ok(TextMatches {
        lines: collector.lines,
        truncated: collector.truncated,
    })
}

fn name_matches(
    re: &Regex,
    name: &str,
    cancel: &CancelToken,
    budget: Duration,
) -> Vec<Range<usize>> {
    let guard = Guard {
        cancel,
        deadline: Instant::now() + budget,
        abort: Cell::new(None),
    };
    let found = line_matches(re, name, usize::MAX - 1, &guard).unwrap_or_default();
    let mut chars = Scalars {
        text: name,
        byte: 0,
        scalar: 0,
    };
    found
        .into_iter()
        .filter(|r| !r.is_empty())
        .map(|r| chars.at(r.start)..chars.at(r.end))
        .collect()
}

/// Searches the files under `root` that pass `filter` (the file-type filter
/// of the current view; pass `&|_| true` for all files).
///
/// Each file with content or name matches is passed to `on_file` as soon as
/// it is searched, in file-name order. The search stops with
/// [`SearchError::Cancelled`] once `cancel` is set, and with
/// [`SearchError::Timeout`] when a regex exhausts its budget. An empty pattern
/// searches nothing.
pub fn search_workspace(
    root: &Path,
    query: &SearchQuery,
    limits: &SearchLimits,
    filter: &dyn Fn(&Path) -> bool,
    cancel: &CancelToken,
    on_file: &mut dyn FnMut(FileMatches),
) -> Result<SearchSummary, SearchError> {
    let mut summary = SearchSummary::default();
    if query.pattern.is_empty() {
        return Ok(summary);
    }
    let re = compile(query)?;
    let walker = ignore::WalkBuilder::new(root)
        .standard_filters(false)
        .hidden(true)
        .follow_links(false)
        .sort_by_file_name(std::cmp::Ord::cmp)
        .build();
    for entry in walker {
        if cancel.is_cancelled() {
            return Err(SearchError::Cancelled);
        }
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.path();
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            || !filter(path)
        {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let names = name_matches(&re, &name, cancel, limits.regex_budget);
        let mut skipped = None;
        let mut content = None;
        match entry.metadata() {
            Err(e) => skipped = Some(SkipReason::Unreadable(e.to_string())),
            Ok(meta) if meta.len() > limits.max_file_bytes => {
                skipped = Some(SkipReason::TooLarge { bytes: meta.len() });
            }
            Ok(_) => match std::fs::read(path) {
                Err(e) => skipped = Some(SkipReason::Unreadable(e.to_string())),
                Ok(bytes) => {
                    let text = sumi_text::load_text(&bytes, None, sumi_text::LineEnding::Lf).text;
                    if text.contains('\0') {
                        skipped = Some(SkipReason::Binary);
                    } else {
                        summary.files_searched += 1;
                        let found =
                            search_text(&re, &text, limits, cancel).map_err(
                                |abort| match abort {
                                    Abort::Cancelled => SearchError::Cancelled,
                                    Abort::Timeout => SearchError::Timeout {
                                        path: path.to_path_buf(),
                                    },
                                },
                            )?;
                        content = Some(found);
                    }
                }
            },
        }
        if let Some(reason) = skipped {
            summary.skipped.push(SkippedFile {
                path: path.to_path_buf(),
                reason,
            });
        }
        let (lines, truncated) = content.map_or((Vec::new(), false), |c| (c.lines, c.truncated));
        if lines.is_empty() && names.is_empty() {
            continue;
        }
        summary.files_with_matches += 1;
        on_file(FileMatches {
            path: path.to_path_buf(),
            relative: path.strip_prefix(root).unwrap_or(path).to_path_buf(),
            name_matches: names,
            lines,
            truncated,
        });
    }
    if cancel.is_cancelled() {
        return Err(SearchError::Cancelled);
    }
    Ok(summary)
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn q(pattern: &str) -> SearchQuery {
        SearchQuery {
            pattern: pattern.into(),
            ..SearchQuery::default()
        }
    }

    fn text_hits(text: &str, query: &SearchQuery) -> Result<TextMatches, Abort> {
        let re = compile(query).map_err(|_| Abort::Timeout)?;
        search_text(&re, text, &SearchLimits::default(), &CancelToken::new())
    }

    fn columns(text: &str, query: &SearchQuery) -> Vec<(usize, Vec<Range<usize>>)> {
        text_hits(text, query)
            .map(|m| m.lines.into_iter().map(|l| (l.line, l.columns)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn literal_search_is_case_insensitive_by_default() {
        let got = columns("Alpha beta\nno\nALPHA a.b\n", &q("alpha"));
        assert_eq!(got, vec![(0, vec![0..5]), (2, vec![0..5])]);
        let dot = columns("a.b axb\n", &q("a.b"));
        assert_eq!(dot, vec![(0, vec![0..3])]);
        let sensitive = SearchQuery {
            case_sensitive: true,
            ..q("ALPHA")
        };
        assert_eq!(columns("Alpha\nALPHA\n", &sensitive), vec![(1, vec![0..5])]);
    }

    #[test]
    fn whole_word_uses_unicode_letters_and_does_not_segment_cjk() {
        let ww = |p: &str| SearchQuery {
            whole_word: true,
            ..q(p)
        };
        assert_eq!(
            columns("cat cats _cat café cat\n", &ww("cat")),
            vec![(0, vec![0..3, 19..22])]
        );
        assert_eq!(columns("中文搜索\n", &ww("中文")), vec![]);
        assert_eq!(columns("中文 搜索\n", &ww("中文")), vec![(0, vec![0..2])]);
    }

    #[test]
    fn ranges_are_scalar_offsets_in_line_and_document() {
        let text = "前言\n😀 x 😀x\n";
        let hits = text_hits(text, &q("x"))
            .map(|m| m.lines)
            .unwrap_or_default();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 1);
        assert_eq!(hits[0].text, "😀 x 😀x");
        assert_eq!(hits[0].columns, vec![2..3, 5..6]);
        assert_eq!(hits[0].ranges, vec![5..6, 8..9]);
    }

    #[test]
    fn regex_contract_lookaround_named_groups_and_zero_length() {
        let re = |p: &str| SearchQuery {
            regex: true,
            ..q(p)
        };
        assert_eq!(
            columns("price: $10, cost 20\n", &re(r"(?<=\$)(?<n>\d+)")),
            vec![(0, vec![8..10])]
        );
        // Zero-length matches advance by one scalar and are reported once.
        assert_eq!(
            columns("ab\n", &re("x*")),
            vec![(0, vec![0..0, 1..1, 2..2])]
        );
        assert_eq!(columns("a😀\n", &re("")), vec![(0, vec![0..0, 1..1, 2..2])]);
        // Line-oriented: `$` matches at each line end.
        assert_eq!(columns("ab\ncd\n", &re("b$")), vec![(0, vec![1..2])]);
    }

    #[test]
    fn invalid_regex_is_an_error() {
        let query = SearchQuery {
            regex: true,
            ..q("(unclosed")
        };
        assert!(matches!(
            compile(&query),
            Err(SearchError::InvalidPattern(_))
        ));
    }

    #[test]
    fn catastrophic_backtracking_is_a_timeout_not_a_hang() {
        // F01 (A11): the backtrack limit ends the search with an error.
        let query = SearchQuery {
            regex: true,
            ..q(r"(a+)+(?=b)\1c")
        };
        let text = format!("{}\n", "a".repeat(40));
        assert_eq!(text_hits(&text, &query).err(), Some(Abort::Timeout));
    }

    #[test]
    fn matches_per_file_are_capped() {
        let text = "x x x x x\n".repeat(10);
        let hits = text_hits(&text, &q("x")).ok();
        let total: usize = hits
            .as_ref()
            .map_or(0, |m| m.lines.iter().map(|l| l.columns.len()).sum());
        assert_eq!(total, MAX_MATCHES_PER_FILE);
        assert_eq!(hits.map(|m| m.truncated), Some(true));
        let exact = "x\n".repeat(MAX_MATCHES_PER_FILE);
        assert_eq!(text_hits(&exact, &q("x")).map(|m| m.truncated), Ok(false));
    }

    #[test]
    fn cancelled_token_stops_text_search() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let re = compile(&q("x")).ok();
        let got = re.map(|re| search_text(&re, "x\n", &SearchLimits::default(), &cancel).err());
        assert_eq!(got, Some(Some(Abort::Cancelled)));
    }

    mod disk {
        use super::*;
        use pretty_assertions::assert_eq;
        use std::fs;

        fn workspace() -> Option<tempfile::TempDir> {
            let dir = tempfile::tempdir().ok()?;
            let root = dir.path();
            fs::create_dir_all(root.join("notes")).ok()?;
            fs::create_dir_all(root.join(".git")).ok()?;
            fs::write(root.join("a.md"), "hello world\r\nsecond hello\r\n").ok()?;
            fs::write(root.join("notes").join("b.md"), "nothing here\n").ok()?;
            fs::write(root.join("notes").join("hello.md"), "no match\n").ok()?;
            fs::write(root.join(".hidden.md"), "hello\n").ok()?;
            fs::write(root.join(".git").join("x.md"), "hello\n").ok()?;
            fs::write(root.join("bin.dat"), b"hello\0\x01").ok()?;
            fs::write(root.join("c.txt"), "hello txt\n").ok()?;
            let mut big = "hello\n".repeat(10);
            big.push_str(&"z".repeat(usize::try_from(MAX_SEARCH_FILE_BYTES).ok()?));
            fs::write(root.join("big.md"), big).ok()?;
            // UTF-16 with BOM decodes like the editor does.
            let mut utf16 = vec![0xFF, 0xFE];
            for unit in "x\nhello utf16\n".encode_utf16() {
                utf16.extend_from_slice(&unit.to_le_bytes());
            }
            fs::write(root.join("u16.md"), utf16).ok()?;
            Some(dir)
        }

        fn run(
            root: &Path,
            query: &SearchQuery,
            filter: &dyn Fn(&Path) -> bool,
            cancel: &CancelToken,
        ) -> (Result<SearchSummary, SearchError>, Vec<FileMatches>) {
            let mut files = Vec::new();
            let result = search_workspace(
                root,
                query,
                &SearchLimits::default(),
                filter,
                cancel,
                &mut |f| files.push(f),
            );
            (result, files)
        }

        #[test]
        fn searches_workspace_with_budgets_and_name_matches() {
            let Some(dir) = workspace() else {
                panic!("temp workspace");
            };
            let root = dir.path();
            let is_md = |p: &Path| p.extension().is_some_and(|e| e == "md");
            let (result, files) = run(root, &q("hello"), &is_md, &CancelToken::new());
            let Ok(summary) = result else {
                panic!("search failed: {result:?}");
            };
            let rel: Vec<PathBuf> = files.iter().map(|f| f.relative.clone()).collect();
            assert_eq!(
                rel,
                vec![
                    PathBuf::from("a.md"),
                    PathBuf::from("notes").join("hello.md"),
                    PathBuf::from("u16.md"),
                ]
            );
            // CRLF is normalized: ranges index the LF text the editor opens.
            assert_eq!(files[0].lines.len(), 2);
            assert_eq!(files[0].lines[1].line, 1);
            assert_eq!(files[0].lines[1].ranges, vec![19..24]);
            // File-name match supplements the results.
            assert_eq!(files[1].name_matches, vec![0..5]);
            assert!(files[1].lines.is_empty());
            assert_eq!(files[2].lines[0].line, 1);
            assert!(
                summary.skipped.iter().any(|s| s.path.ends_with("big.md")
                    && matches!(s.reason, SkipReason::TooLarge { .. }))
            );
            assert_eq!(summary.files_with_matches, 3);
        }

        #[test]
        fn binary_files_are_skipped_and_reported() {
            let Some(dir) = workspace() else {
                panic!("temp workspace");
            };
            let (result, files) = run(dir.path(), &q("hello"), &|_| true, &CancelToken::new());
            let Ok(summary) = result else {
                panic!("search failed");
            };
            assert!(files.iter().any(|f| f.relative == Path::new("c.txt")));
            assert!(!files.iter().any(|f| f.relative == Path::new("bin.dat")));
            assert!(
                summary
                    .skipped
                    .iter()
                    .any(|s| s.path.ends_with("bin.dat") && s.reason == SkipReason::Binary)
            );
        }

        #[test]
        fn cancellation_and_empty_pattern() {
            let Some(dir) = workspace() else {
                panic!("temp workspace");
            };
            let cancel = CancelToken::new();
            cancel.cancel();
            let (result, files) = run(dir.path(), &q("hello"), &|_| true, &cancel);
            assert_eq!(result.err(), Some(SearchError::Cancelled));
            assert!(files.is_empty());
            let (result, files) = run(dir.path(), &q(""), &|_| true, &CancelToken::new());
            assert_eq!(result.ok(), Some(SearchSummary::default()));
            assert!(files.is_empty());
        }
    }
}
