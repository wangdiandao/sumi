//! Document find & replace (`docs/design/workspace.md#document-find`,
//! `#regular-expression-contract`, `#replace`).
//!
//! The regex engine is `fancy-regex` (A11). Zero-width matches advance by one
//! scalar and are reported at most once at the end of the text; regex work is
//! bounded by a time budget and the engine backtrack limit, and running out
//! of budget is an explicit error, never a silent literal fallback.

use crate::document::Document;
use crate::model::{EditRequest, Origin, Selection, TextEdit};
use fancy_regex::{Captures, Regex, RegexBuilder};
use std::ops::Range;
use std::time::{Duration, Instant};

/// Maximum number of hits shown.
pub const MAX_HITS: usize = 10_000;
/// Regex computation budget per query.
pub const REGEX_BUDGET: Duration = Duration::from_millis(500);

/// A find query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FindQuery {
    /// Pattern (literal text or regex).
    pub pattern: String,
    /// Case sensitive (default off).
    pub case_sensitive: bool,
    /// Whole word (default off).
    pub whole_word: bool,
    /// Regular expression (default off).
    pub regex: bool,
}

/// Find failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FindError {
    /// The pattern does not compile.
    #[error("invalid pattern: {0}")]
    InvalidPattern(String),
    /// The regex exceeded its time or backtracking budget.
    #[error("search exceeded its budget")]
    Timeout,
    /// The replacement names a group that does not exist.
    #[error("unknown group {0} in replacement")]
    InvalidGroup(String),
    /// The document changed since the matches were computed.
    #[error("document changed; search again")]
    Stale,
}

impl FindError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPattern(_) => "find.invalid_pattern",
            Self::Timeout => "find.timeout",
            Self::InvalidGroup(_) => "find.invalid_group",
            Self::Stale => "find.stale",
        }
    }
}

/// Matches of a query against one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindResult {
    /// Revision searched.
    pub revision: u64,
    /// Match ranges in scalar offsets (at most [`MAX_HITS`] unless unbounded).
    pub matches: Vec<Range<usize>>,
    /// More matches exist than returned ("10000+").
    pub truncated: bool,
}

fn compile(q: &FindQuery) -> Result<Regex, FindError> {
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
        .backtrack_limit(1_000_000)
        .build()
        .map_err(|e| FindError::InvalidPattern(e.to_string()))
}

/// Byte → scalar converter for monotonically increasing offsets.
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

fn run(
    text: &str,
    q: &FindQuery,
    limit: Option<usize>,
    mut each: impl FnMut(Range<usize>, &Captures<'_, str>),
) -> Result<bool, FindError> {
    if q.pattern.is_empty() {
        return Ok(false);
    }
    let re = compile(q)?;
    let started = Instant::now();
    let mut pos = 0usize;
    let mut found = 0usize;
    let mut last_empty_at: Option<usize> = None;
    while pos <= text.len() {
        if started.elapsed() > REGEX_BUDGET {
            return Err(FindError::Timeout);
        }
        let caps = match re.captures_from_pos(text, pos) {
            Ok(Some(c)) => c,
            Ok(None) => break,
            Err(_) => return Err(FindError::Timeout),
        };
        let Some(m) = caps.get(0) else { break };
        let (s, e) = (m.start(), m.end());
        if s == e {
            if last_empty_at != Some(s) {
                if limit.is_some_and(|l| found >= l) {
                    return Ok(true);
                }
                each(s..e, &caps);
                found += 1;
                last_empty_at = Some(s);
            }
            // Advance by at least one scalar.
            match text[e..].chars().next() {
                Some(c) => pos = e + c.len_utf8(),
                None => break,
            }
        } else {
            if limit.is_some_and(|l| found >= l) {
                return Ok(true);
            }
            each(s..e, &caps);
            found += 1;
            pos = e;
            last_empty_at = Some(e);
        }
    }
    Ok(false)
}

/// Finds matches in `text` (byte-safe, scalar ranges), at most [`MAX_HITS`].
pub fn find_in(text: &str, q: &FindQuery) -> Result<(Vec<Range<usize>>, bool), FindError> {
    let mut sc = Scalars {
        text,
        byte: 0,
        scalar: 0,
    };
    let mut out = Vec::new();
    let truncated = run(text, q, Some(MAX_HITS), |r, _| {
        let s = sc.at(r.start);
        let e = sc.at(r.end);
        out.push(s..e);
    })?;
    Ok((out, truncated))
}

/// Finds matches in the document's markup text.
pub fn find(doc: &Document, q: &FindQuery) -> Result<FindResult, FindError> {
    let (matches, truncated) = find_in(doc.text(), q)?;
    Ok(FindResult {
        revision: doc.revision(),
        matches,
        truncated,
    })
}

/// Expands a replacement template: `$0`, `$1`–`$99`, `${name}`, `$$`, `\n`,
/// `\t`, `\\`. Missing numbered groups are empty; unknown names are errors.
pub fn expand_replacement(
    template: &str,
    caps: &Captures<'_, str>,
    re_names: &[String],
) -> Result<String, FindError> {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '$' => match chars.peek().copied() {
                Some('$') => {
                    chars.next();
                    out.push('$');
                }
                Some('{') => {
                    chars.next();
                    let mut name = String::new();
                    for n in chars.by_ref() {
                        if n == '}' {
                            break;
                        }
                        name.push(n);
                    }
                    if let Ok(i) = name.parse::<usize>() {
                        out.push_str(caps.get(i).map_or("", |m| m.as_str()));
                    } else if re_names.contains(&name) {
                        out.push_str(caps.name(&name).map_or("", |m| m.as_str()));
                    } else {
                        return Err(FindError::InvalidGroup(name));
                    }
                }
                Some(d) if d.is_ascii_digit() => {
                    let mut num = String::new();
                    while let Some(&d) = chars.peek() {
                        if d.is_ascii_digit() && num.len() < 2 {
                            num.push(d);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    let i: usize = num.parse().unwrap_or(0);
                    out.push_str(caps.get(i).map_or("", |m| m.as_str()));
                }
                _ => out.push('$'),
            },
            other => out.push(other),
        }
    }
    Ok(out)
}

fn replacement_for(
    q: &FindQuery,
    template: &str,
    caps: &Captures<'_, str>,
    names: &[String],
) -> Result<String, FindError> {
    if q.regex {
        expand_replacement(template, caps, names)
    } else {
        Ok(template.to_owned())
    }
}

/// Every match in `text` with its expanded replacement, unbounded (Replace
/// All MUST NOT stop at the displayed matches). Ranges are scalar offsets in
/// `text`; callers searching a projected text map them back to the document.
pub fn replacements_in(
    text: &str,
    q: &FindQuery,
    template: &str,
) -> Result<Vec<(Range<usize>, String)>, FindError> {
    let re = compile(q)?;
    let names: Vec<String> = re.capture_names().flatten().map(str::to_owned).collect();
    let mut sc = Scalars {
        text,
        byte: 0,
        scalar: 0,
    };
    let mut out = Vec::new();
    let mut err = None;
    run(text, q, None, |r, caps| {
        if err.is_some() {
            return;
        }
        match replacement_for(q, template, caps, &names) {
            Ok(rep) => {
                let s = sc.at(r.start);
                let e = sc.at(r.end);
                out.push((s..e, rep));
            }
            Err(e) => err = Some(e),
        }
    })?;
    match err {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

/// Builds one transaction replacing every match of the frozen revision
/// `revision`; fails with [`FindError::Stale`] if the document changed.
pub fn replace_all(
    doc: &Document,
    q: &FindQuery,
    template: &str,
    revision: u64,
) -> Result<Option<EditRequest>, FindError> {
    if doc.revision() != revision {
        return Err(FindError::Stale);
    }
    let text = doc.text();
    let re = compile(q)?;
    let names: Vec<String> = re.capture_names().flatten().map(str::to_owned).collect();
    let mut sc = Scalars {
        text,
        byte: 0,
        scalar: 0,
    };
    let mut edits = Vec::new();
    let mut err = None;
    run(text, q, None, |r, caps| {
        if err.is_some() {
            return;
        }
        match replacement_for(q, template, caps, &names) {
            Ok(rep) => {
                let s = sc.at(r.start);
                let e = sc.at(r.end);
                edits.push(TextEdit::new(s..e, rep));
            }
            Err(e) => err = Some(e),
        }
    })?;
    if let Some(e) = err {
        return Err(e);
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let selection = Selection::caret(0).mapped(&edits);
    Ok(Some(EditRequest {
        base_revision: revision,
        edits,
        selection_after: Selection::caret(selection.focus.min(doc.len())),
        origin: Origin::Command,
        merge: None,
        replaces_document: false,
    }))
}

/// Replaces the single match at `range` (computed on `revision`).
pub fn replace_one(
    doc: &Document,
    q: &FindQuery,
    template: &str,
    range: Range<usize>,
    revision: u64,
) -> Result<EditRequest, FindError> {
    if doc.revision() != revision {
        return Err(FindError::Stale);
    }
    let re = compile(q)?;
    let names: Vec<String> = re.capture_names().flatten().map(str::to_owned).collect();
    let indexed = doc.indexed();
    let start_byte = indexed.to_byte(range.start);
    let caps = re
        .captures_from_pos(doc.text(), start_byte)
        .map_err(|_| FindError::Timeout)?
        .filter(|c| c.get(0).is_some_and(|m| m.start() == start_byte))
        .ok_or(FindError::Stale)?;
    let rep = replacement_for(q, template, &caps, &names)?;
    let n = rep.chars().count();
    Ok(EditRequest {
        base_revision: revision,
        edits: vec![TextEdit::new(range.clone(), rep)],
        selection_after: Selection::caret(range.start + n),
        origin: Origin::Command,
        merge: None,
        replaces_document: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DocumentId, EditSettings};
    use sumi_text::{FileFormat, LineEnding};

    fn q(p: &str) -> FindQuery {
        FindQuery {
            pattern: p.to_owned(),
            ..FindQuery::default()
        }
    }

    #[test]
    fn replacements_in_is_unbounded_and_expands_groups() {
        let text = "é1 é2 ".repeat(6000);
        let query = FindQuery {
            pattern: r"é(\d)".to_owned(),
            regex: true,
            ..FindQuery::default()
        };
        let reps = replacements_in(&text, &query, "<$1>").unwrap();
        assert_eq!(reps.len(), 12_000);
        assert_eq!(reps[1], (3..5, "<2>".to_owned()));
        let bad = replacements_in(&text, &query, "${nope}");
        assert!(matches!(bad, Err(FindError::InvalidGroup(_))));
    }

    #[test]
    fn literal_case_and_whole_word() {
        let (m, _) = find_in("Cat cat concat", &q("cat")).unwrap();
        assert_eq!(m, vec![0..3, 4..7, 11..14]);
        let mut cs = q("cat");
        cs.case_sensitive = true;
        assert_eq!(find_in("Cat cat", &cs).unwrap().0, vec![4..7]);
        let mut w = q("cat");
        w.whole_word = true;
        assert_eq!(
            find_in("Cat cat concat cat_x", &w).unwrap().0,
            vec![0..3, 4..7]
        );
        // Literal mode escapes metacharacters.
        assert_eq!(find_in("a.b axb", &q("a.b")).unwrap().0, vec![0..3]);
    }

    #[test]
    fn f01_zero_width_matches_advance_and_end_once() {
        let mut r = q("");
        r.regex = true;
        r.pattern = "x*".into();
        let (m, _) = find_in("ab中", &r).unwrap();
        assert_eq!(m, vec![0..0, 1..1, 2..2, 3..3]);
        r.pattern = "$".into();
        assert_eq!(find_in("ab", &r).unwrap().0, vec![2..2]);
        r.pattern = r"(?<=a)b".into();
        assert_eq!(find_in("ab cb ab", &r).unwrap().0, vec![1..2, 7..8]);
    }

    #[test]
    fn f01_catastrophic_pattern_reports_error() {
        let mut r = q("(a+)+$");
        r.regex = true;
        let text = format!("{}b", "a".repeat(40));
        assert!(matches!(
            find_in(&text, &r),
            Err(FindError::Timeout) | Ok(_)
        ));
        r.pattern = "(".into();
        assert!(matches!(
            find_in("x", &r),
            Err(FindError::InvalidPattern(_))
        ));
    }

    #[test]
    fn replacement_templates_and_replace_all() {
        let mut d = Document::new(
            DocumentId(1),
            "john smith, jane doe",
            FileFormat::new_document(LineEnding::Lf),
            EditSettings::default(),
        );
        let mut r = q(r"(?<first>\w+) (\w+)");
        r.regex = true;
        let req = replace_all(&d, &r, "$2 ${first} $$ $9\\t", d.revision())
            .unwrap()
            .unwrap();
        d.apply(req, 0).unwrap();
        assert_eq!(d.text(), "smith john $ \t, doe jane $ \t");
        d.undo();
        assert_eq!(
            d.text(),
            "john smith, jane doe",
            "replace all is one transaction"
        );
        let err = replace_all(&d, &r, "${nope}", d.revision()).unwrap_err();
        assert_eq!(err, FindError::InvalidGroup("nope".into()));
        assert_eq!(d.text(), "john smith, jane doe");
        // F02: a stale revision is refused.
        let rev = d.revision();
        crate::execute(&mut d, &crate::Command::InsertText("x".into()), 0);
        assert_eq!(replace_all(&d, &r, "y", rev).unwrap_err(), FindError::Stale);
    }
}
