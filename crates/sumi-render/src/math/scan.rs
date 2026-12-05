//! Lightweight TeX scanner for Sumi's numbering / label / macro layer
//! ([A3](../../../../docs/architecture.md#a3)).
//!
//! RaTeX does the real parsing and layout; this scanner only finds the
//! constructs Sumi owns: numbered environments and their rows, `\tag`,
//! `\notag` / `\nonumber`, `\label`, `\ref` / `\eqref`, macro definitions and
//! xypic. All ranges are byte ranges in the formula source.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokKind {
    /// Control sequence; the name is `src[start + 1..end]`.
    Cs,
    /// `{`
    Open,
    /// `}`
    Close,
    /// Whitespace run.
    Space,
    /// Any other character.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tok {
    pub kind: TokKind,
    pub start: usize,
    pub end: usize,
}

impl Tok {
    pub(crate) fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }

    pub(crate) fn name<'a>(&self, src: &'a str) -> &'a str {
        if self.kind == TokKind::Cs {
            &src[self.start + 1..self.end]
        } else {
            ""
        }
    }
}

/// Splits TeX into tokens, dropping `%` comments.
pub(crate) fn tokenize(src: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut it = src.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let tok = match c {
            '\\' => {
                let mut end = i + 1;
                match it.peek().copied() {
                    Some((_, n)) if n.is_ascii_alphabetic() => {
                        while let Some(&(j, n)) = it.peek() {
                            if !n.is_ascii_alphabetic() {
                                break;
                            }
                            end = j + n.len_utf8();
                            it.next();
                        }
                    }
                    Some((j, n)) => {
                        end = j + n.len_utf8();
                        it.next();
                    }
                    None => {}
                }
                Tok {
                    kind: TokKind::Cs,
                    start: i,
                    end,
                }
            }
            '%' => {
                while let Some(&(_, n)) = it.peek() {
                    if n == '\n' {
                        break;
                    }
                    it.next();
                }
                continue;
            }
            '{' => Tok {
                kind: TokKind::Open,
                start: i,
                end: i + 1,
            },
            '}' => Tok {
                kind: TokKind::Close,
                start: i,
                end: i + 1,
            },
            c if c.is_whitespace() => {
                let mut end = i + c.len_utf8();
                while let Some(&(j, n)) = it.peek() {
                    if !n.is_whitespace() {
                        break;
                    }
                    end = j + n.len_utf8();
                    it.next();
                }
                Tok {
                    kind: TokKind::Space,
                    start: i,
                    end,
                }
            }
            c => Tok {
                kind: TokKind::Other,
                start: i,
                end: i + c.len_utf8(),
            },
        };
        out.push(tok);
    }
    out
}

/// A TeX argument: either a braced group or a single token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Arg {
    /// Content range (inside the braces).
    pub content: Range<usize>,
    /// Index of the first token after the argument.
    pub next: usize,
    /// End byte of the argument (after the closing brace).
    pub end: usize,
}

pub(crate) fn skip_spaces(toks: &[Tok], mut i: usize) -> usize {
    while toks.get(i).is_some_and(|t| t.kind == TokKind::Space) {
        i += 1;
    }
    i
}

/// Reads an argument starting at token `i` (after optional spaces).
pub(crate) fn read_arg(toks: &[Tok], i: usize) -> Option<Arg> {
    let i = skip_spaces(toks, i);
    let first = toks.get(i)?;
    match first.kind {
        TokKind::Open => {
            let mut depth = 0usize;
            for (j, t) in toks.iter().enumerate().skip(i) {
                match t.kind {
                    TokKind::Open => depth += 1,
                    TokKind::Close => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(Arg {
                                content: first.end..t.start,
                                next: j + 1,
                                end: t.end,
                            });
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        TokKind::Close => None,
        _ => Some(Arg {
            content: first.start..first.end,
            next: i + 1,
            end: first.end,
        }),
    }
}

/// Reads an optional `[...]` argument at token `i` (after optional spaces).
pub(crate) fn read_optional(src: &str, toks: &[Tok], i: usize) -> Option<Arg> {
    let i = skip_spaces(toks, i);
    let first = toks.get(i)?;
    if first.kind != TokKind::Other || first.text(src) != "[" {
        return None;
    }
    let mut depth = 0usize;
    for (j, t) in toks.iter().enumerate().skip(i + 1) {
        match t.kind {
            TokKind::Open => depth += 1,
            TokKind::Close => depth = depth.saturating_sub(1),
            TokKind::Other if depth == 0 && t.text(src) == "]" => {
                return Some(Arg {
                    content: first.end..t.start,
                    next: j + 1,
                    end: t.end,
                });
            }
            _ => {}
        }
    }
    None
}

/// Environments Sumi numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnvFamily {
    /// `equation`: one number.
    Equation,
    /// `multline`: one number for all rows.
    Multline,
    /// `align`: one number per row.
    Align,
    /// `gather`: one number per row.
    Gather,
    /// `alignat`: one number per row.
    Alignat,
    /// `flalign`: one number per row.
    Flalign,
}

impl EnvFamily {
    pub(crate) fn parse(name: &str) -> Option<(Self, bool)> {
        let (base, starred) = match name.strip_suffix('*') {
            Some(b) => (b, true),
            None => (name, false),
        };
        let family = match base {
            "equation" => Self::Equation,
            "multline" => Self::Multline,
            "align" => Self::Align,
            "gather" => Self::Gather,
            "alignat" => Self::Alignat,
            "flalign" => Self::Flalign,
            _ => return None,
        };
        Some((family, starred))
    }

    /// One number for the whole environment.
    pub(crate) fn single_number(self) -> bool {
        matches!(self, Self::Equation | Self::Multline)
    }

    /// The RaTeX environment used for rendering: always unnumbered, because
    /// Sumi injects the numbers. `multline` and `flalign` are not in RaTeX.
    pub(crate) fn render_name(self) -> &'static str {
        match self {
            Self::Equation => "equation*",
            Self::Multline | Self::Gather => "gather*",
            Self::Align | Self::Flalign => "align*",
            Self::Alignat => "alignat*",
        }
    }
}

/// `\tag{…}` / `\tag*{…}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TagUse {
    /// Raw text-mode content.
    pub text: String,
    pub star: bool,
    /// Whole construct.
    pub range: Range<usize>,
}

/// One numbered line: a row of a per-row environment, a whole single-number
/// environment, or the formula itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LineInfo {
    pub tags: Vec<TagUse>,
    pub labels: Vec<(String, Range<usize>)>,
    pub notag: Vec<Range<usize>>,
    /// Insertion point for an injected `\tag` (row end).
    pub end: usize,
    pub has_content: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EnvInfo {
    pub family: EnvFamily,
    pub starred: bool,
    pub begin_name: Range<usize>,
    pub end_name: Option<Range<usize>>,
    pub rows: Vec<LineInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RefUse {
    pub label: String,
    /// `\eqref` (parenthesized) rather than `\ref`.
    pub eq: bool,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DefKind {
    /// `\newcommand` / `\renewcommand`: redefinition allowed (MathJax semantics).
    Command,
    /// `\providecommand`.
    Provide,
    /// `\def` family.
    Def,
    /// `\DeclareMathOperator` (`star` = limits).
    Operator { star: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacroDef {
    pub kind: DefKind,
    /// Control sequence including the backslash.
    pub name: String,
    /// Whole definition.
    pub range: Range<usize>,
    /// The defining command token.
    pub command: Range<usize>,
    /// Raw `[n]` arity text (may be empty).
    pub arity: String,
    /// Raw body.
    pub body: String,
    /// Raw definition text.
    pub raw: String,
}

impl MacroDef {
    /// Definition text that works whether or not the name already exists.
    pub(crate) fn normalized(&self) -> String {
        let n = &self.name;
        match self.kind {
            DefKind::Command => format!(
                "\\providecommand{{{n}}}{{}}\\renewcommand{{{n}}}{}{{{}}}",
                self.arity, self.body
            ),
            DefKind::Operator { star } => format!(
                "\\providecommand{{{n}}}{{}}\\renewcommand{{{n}}}{{\\operatorname{}{{{}}}}}",
                if star { "*" } else { "" },
                self.body
            ),
            DefKind::Provide | DefKind::Def => self.raw.clone(),
        }
    }
}

/// Result of scanning one formula.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Analysis {
    pub envs: Vec<EnvInfo>,
    /// Tags / labels / notag outside any numbered environment.
    pub formula: LineInfo,
    pub refs: Vec<RefUse>,
    pub defs: Vec<MacroDef>,
    pub xypic: Option<Range<usize>>,
}

enum Frame {
    Group,
    Env {
        name: String,
        numbered: Option<usize>,
    },
}

fn current_env(stack: &[Frame]) -> Option<usize> {
    stack.iter().rev().find_map(|f| match f {
        Frame::Env {
            numbered: Some(i), ..
        } => Some(*i),
        _ => None,
    })
}

fn line_mut<'a>(a: &'a mut Analysis, stack: &[Frame]) -> &'a mut LineInfo {
    match current_env(stack) {
        Some(i) => match a.envs[i].rows.last_mut() {
            Some(row) => row,
            None => &mut a.formula,
        },
        None => &mut a.formula,
    }
}

fn arg_text(src: &str, arg: &Arg) -> String {
    src[arg.content.clone()].trim().to_owned()
}

/// Scans one formula.
pub(crate) fn analyze(src: &str) -> Analysis {
    let toks = tokenize(src);
    let mut a = Analysis::default();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0;
    while let Some(&tok) = toks.get(i) {
        i += 1;
        match tok.kind {
            TokKind::Space => continue,
            TokKind::Open => {
                stack.push(Frame::Group);
                line_mut(&mut a, &stack).has_content = true;
                continue;
            }
            TokKind::Close => {
                if matches!(stack.last(), Some(Frame::Group)) {
                    stack.pop();
                }
                continue;
            }
            TokKind::Other => {
                line_mut(&mut a, &stack).has_content = true;
                continue;
            }
            TokKind::Cs => {}
        }
        match tok.name(src) {
            "begin" => {
                let Some(arg) = read_arg(&toks, i) else {
                    continue;
                };
                i = arg.next;
                let name = arg_text(src, &arg);
                line_mut(&mut a, &stack).has_content = true;
                let numbered = match EnvFamily::parse(&name) {
                    Some((family, starred)) if current_env(&stack).is_none() => {
                        a.envs.push(EnvInfo {
                            family,
                            starred,
                            begin_name: arg.content.clone(),
                            end_name: None,
                            rows: vec![LineInfo::default()],
                        });
                        Some(a.envs.len() - 1)
                    }
                    _ => None,
                };
                if name == "xy" && a.xypic.is_none() {
                    a.xypic = Some(tok.start..arg.end);
                }
                stack.push(Frame::Env { name, numbered });
            }
            "end" => {
                let Some(arg) = read_arg(&toks, i) else {
                    continue;
                };
                i = arg.next;
                let name = arg_text(src, &arg);
                let Some(pos) = stack
                    .iter()
                    .rposition(|f| matches!(f, Frame::Env { name: n, .. } if *n == name))
                else {
                    continue;
                };
                if let Frame::Env {
                    numbered: Some(e), ..
                } = stack[pos]
                {
                    let env = &mut a.envs[e];
                    env.end_name = Some(arg.content.clone());
                    if let Some(row) = env.rows.last_mut() {
                        row.end = tok.start;
                    }
                }
                stack.truncate(pos);
            }
            "\\" | "cr" => {
                let top_numbered = match stack.last() {
                    Some(Frame::Env { numbered, .. }) => *numbered,
                    _ => None,
                };
                if let Some(e) = top_numbered {
                    let env = &mut a.envs[e];
                    if let Some(row) = env.rows.last_mut() {
                        row.end = tok.start;
                    }
                    env.rows.push(LineInfo::default());
                    // `\\[2pt]` spacing is not row content.
                    if let Some(opt) = read_optional(src, &toks, i) {
                        i = opt.next;
                    }
                } else {
                    line_mut(&mut a, &stack).has_content = true;
                }
            }
            "tag" => {
                let mut j = skip_spaces(&toks, i);
                let star = toks
                    .get(j)
                    .is_some_and(|t| t.kind == TokKind::Other && t.text(src) == "*");
                if star {
                    j += 1;
                }
                let Some(arg) = read_arg(&toks, j) else {
                    continue;
                };
                i = arg.next;
                line_mut(&mut a, &stack).tags.push(TagUse {
                    text: arg_text(src, &arg),
                    star,
                    range: tok.start..arg.end,
                });
            }
            "label" => {
                let Some(arg) = read_arg(&toks, i) else {
                    continue;
                };
                i = arg.next;
                line_mut(&mut a, &stack)
                    .labels
                    .push((arg_text(src, &arg), tok.start..arg.end));
            }
            "notag" | "nonumber" => {
                line_mut(&mut a, &stack).notag.push(tok.start..tok.end);
            }
            name @ ("ref" | "eqref") => {
                let Some(arg) = read_arg(&toks, i) else {
                    continue;
                };
                i = arg.next;
                line_mut(&mut a, &stack).has_content = true;
                a.refs.push(RefUse {
                    label: arg_text(src, &arg),
                    eq: name == "eqref",
                    range: tok.start..arg.end,
                });
            }
            name @ ("newcommand" | "renewcommand" | "providecommand") => {
                let mut j = skip_spaces(&toks, i);
                if toks
                    .get(j)
                    .is_some_and(|t| t.kind == TokKind::Other && t.text(src) == "*")
                {
                    j += 1;
                }
                let Some(name_arg) = read_arg(&toks, j) else {
                    continue;
                };
                let mut j = name_arg.next;
                let mut arity = String::new();
                if let Some(opt) = read_optional(src, &toks, j) {
                    arity = format!("[{}]", src[opt.content.clone()].trim());
                    j = opt.next;
                }
                let Some(body) = read_arg(&toks, j) else {
                    continue;
                };
                i = body.next;
                a.defs.push(MacroDef {
                    kind: if name == "providecommand" {
                        DefKind::Provide
                    } else {
                        DefKind::Command
                    },
                    name: arg_text(src, &name_arg),
                    range: tok.start..body.end,
                    command: tok.start..tok.end,
                    arity,
                    body: src[body.content.clone()].to_owned(),
                    raw: src[tok.start..body.end].to_owned(),
                });
            }
            "def" | "gdef" | "edef" | "xdef" => {
                let j = skip_spaces(&toks, i);
                let Some(name_tok) = toks.get(j).filter(|t| t.kind == TokKind::Cs) else {
                    continue;
                };
                let mut k = j + 1;
                while toks.get(k).is_some_and(|t| t.kind != TokKind::Open) {
                    k += 1;
                }
                let Some(body) = read_arg(&toks, k) else {
                    continue;
                };
                i = body.next;
                a.defs.push(MacroDef {
                    kind: DefKind::Def,
                    name: name_tok.text(src).to_owned(),
                    range: tok.start..body.end,
                    command: tok.start..tok.end,
                    arity: String::new(),
                    body: src[body.content.clone()].to_owned(),
                    raw: src[tok.start..body.end].to_owned(),
                });
            }
            "DeclareMathOperator" => {
                let mut j = skip_spaces(&toks, i);
                let star = toks
                    .get(j)
                    .is_some_and(|t| t.kind == TokKind::Other && t.text(src) == "*");
                if star {
                    j += 1;
                }
                let Some(name_arg) = read_arg(&toks, j) else {
                    continue;
                };
                let Some(body) = read_arg(&toks, name_arg.next) else {
                    continue;
                };
                i = body.next;
                a.defs.push(MacroDef {
                    kind: DefKind::Operator { star },
                    name: arg_text(src, &name_arg),
                    range: tok.start..body.end,
                    command: tok.start..tok.end,
                    arity: String::new(),
                    body: src[body.content.clone()].to_owned(),
                    raw: src[tok.start..body.end].to_owned(),
                });
            }
            "xymatrix" | "xy" => {
                if a.xypic.is_none() {
                    a.xypic = Some(tok.start..tok.end);
                }
            }
            _ => line_mut(&mut a, &stack).has_content = true,
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_control_sequences_and_comments() {
        let src = "\\frac{a}{b} % c\n\\\\ \\, é";
        let kinds: Vec<_> = tokenize(src).iter().map(|t| t.text(src)).collect();
        assert_eq!(
            kinds,
            [
                "\\frac", "{", "a", "}", "{", "b", "}", " ", "\n", "\\\\", " ", "\\,", " ", "é"
            ]
        );
    }

    #[test]
    fn finds_rows_tags_and_labels() {
        let src = "\\begin{align}a&=b\\label{x}\\\\c&=d\\notag\\\\e\\tag{T}\\\\\\end{align}";
        let a = analyze(src);
        assert_eq!(a.envs.len(), 1);
        let env = &a.envs[0];
        assert_eq!(env.family, EnvFamily::Align);
        assert_eq!(env.rows.len(), 4);
        assert_eq!(env.rows[0].labels[0].0, "x");
        assert_eq!(env.rows[1].notag.len(), 1);
        assert_eq!(env.rows[2].tags[0].text, "T");
        assert!(!env.rows[3].has_content);
        assert_eq!(&src[env.rows[0].end..env.rows[0].end + 2], "\\\\");
    }

    #[test]
    fn nested_rows_do_not_split() {
        let a = analyze("\\begin{equation}\\begin{cases}a\\\\b\\end{cases}\\end{equation}");
        assert_eq!(a.envs.len(), 1);
        assert_eq!(a.envs[0].rows.len(), 1);
    }

    #[test]
    fn finds_definitions() {
        let a = analyze(
            "\\newcommand{\\sq}[1]{#1^2}\\def\\a#1{#1}\\DeclareMathOperator*{\\am}{argmax}",
        );
        let names: Vec<_> = a.defs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["\\sq", "\\a", "\\am"]);
        assert_eq!(a.defs[0].arity, "[1]");
        assert_eq!(
            a.defs[2].normalized(),
            "\\providecommand{\\am}{}\\renewcommand{\\am}{\\operatorname*{argmax}}"
        );
    }
}
