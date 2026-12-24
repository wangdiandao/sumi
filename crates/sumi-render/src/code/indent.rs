//! Code auto-indentation (`docs/design/editing.md#code-editing-surface`,
//! stack adaptation A5).
//!
//! Languages with a tree-sitter grammar are indented from their syntax tree.
//! Other brace languages keep and adjust the previous line's indentation at
//! brackets; everything else (YAML, Ruby, plain text, …) stays as written.

use super::registry::Language;
use std::ops::Range;
use tree_sitter::{Node, Parser, Tree};

/// New indentation for the lines `lines` of `code`, as `(line, indentation)`;
/// lines that already have it are left out.
///
/// Lines outside `lines` keep their indentation and serve as the reference.
/// `size` is the "Code indent size" setting; code that already indents with
/// tabs keeps using them.
#[must_use]
pub fn auto_indent(
    language: Option<&Language>,
    code: &str,
    lines: Range<usize>,
    size: usize,
) -> Vec<(usize, String)> {
    let Some(language) = language else {
        return Vec::new();
    };
    let rows = Rows::new(code, size);
    let new = if let Some(grammar) = grammar(language.id) {
        let mut parser = Parser::new();
        if parser.set_language(&grammar).is_err() {
            return Vec::new();
        }
        let Some(tree) = parser.parse(code, None) else {
            return Vec::new();
        };
        // The indentation is the block structure of Python: without a valid
        // parse there is nothing safe to derive it from.
        if language.id == "python" && tree.root_node().has_error() {
            return Vec::new();
        }
        by_tree(&rows, &tree, language.id, &lines)
    } else if BRACE_LANGUAGES.contains(&language.id) {
        by_brackets(&rows, &lines)
    } else {
        return Vec::new();
    };
    lines
        .filter(|&i| i < rows.len())
        .filter(|&i| new[i] != rows.indent(i))
        .map(|i| (i, new[i].clone()))
        .collect()
}

fn grammar(id: &str) -> Option<tree_sitter::Language> {
    Some(match id {
        "rust" => tree_sitter_rust::LANGUAGE.into(),
        "javascript" => tree_sitter_javascript::LANGUAGE.into(),
        "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        "json" => tree_sitter_json::LANGUAGE.into(),
        "css" => tree_sitter_css::LANGUAGE.into(),
        "c" => tree_sitter_c::LANGUAGE.into(),
        "c++" => tree_sitter_cpp::LANGUAGE.into(),
        "java" => tree_sitter_java::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        "python" => tree_sitter_python::LANGUAGE.into(),
        "shell" => tree_sitter_bash::LANGUAGE.into(),
        "html" => tree_sitter_html::LANGUAGE.into(),
        _ => return None,
    })
}

/// Languages without a grammar here whose blocks are delimited by brackets.
const BRACE_LANGUAGES: &[&str] = &[
    "actionscript",
    "awk",
    "c#",
    "d",
    "dart",
    "glsl",
    "graphql",
    "groovy",
    "jsonnet",
    "kotlin",
    "less",
    "nginx",
    "objective-c",
    "objective-c++",
    "perl",
    "php",
    "protobuf",
    "scala",
    "scss",
    "solidity",
    "swift",
    "terraform",
    "wgsl",
    "zig",
];

/// The lines of the code with the indentation unit.
struct Rows<'a> {
    code: &'a str,
    /// Byte range of each line without its line feed.
    lines: Vec<Range<usize>>,
    unit: String,
}

impl<'a> Rows<'a> {
    fn new(code: &'a str, size: usize) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        for line in code.split('\n') {
            lines.push(start..start + line.len());
            start += line.len() + 1;
        }
        let tabs = code.lines().any(|l| l.starts_with('\t'));
        Self {
            code,
            lines,
            unit: if tabs {
                "\t".to_owned()
            } else {
                " ".repeat(size.max(1))
            },
        }
    }

    fn len(&self) -> usize {
        self.lines.len()
    }

    fn text(&self, i: usize) -> &'a str {
        &self.code[self.lines[i].clone()]
    }

    fn indent(&self, i: usize) -> &'a str {
        let t = self.text(i);
        &t[..t.len() - t.trim_start_matches([' ', '\t']).len()]
    }

    /// Byte offset of the first visible character, `None` for a blank line.
    fn first(&self, i: usize) -> Option<usize> {
        let t = self.text(i);
        (!t.trim().is_empty()).then(|| self.lines[i].start + self.indent(i).len())
    }

    /// The indentation of line `i` moved like line `from` was.
    fn shifted(&self, new: &[String], from: usize, i: usize) -> String {
        let (old_from, old) = (self.indent(from), self.indent(i));
        if let Some(rest) = old.strip_prefix(old_from) {
            return format!("{}{rest}", new[from]);
        }
        new[from].clone()
    }
}

/// A region whose lines are one level deeper than the line opening it.
#[derive(Debug, Clone)]
struct Span {
    /// Line the levels are relative to.
    row: usize,
    /// Content between the opening and closing token; a line starting at
    /// `inner.end` is aligned with `row`.
    inner: Range<usize>,
    /// Extra levels of the content (0 for Go `switch` bodies).
    levels: usize,
    /// Whether a closing token exists at `inner.end`.
    closed: bool,
}

fn by_tree(rows: &Rows<'_>, tree: &Tree, id: &str, lines: &Range<usize>) -> Vec<String> {
    let root = tree.root_node();
    let mut spans = Vec::new();
    let mut verbatim = Vec::new();
    collect(root, id, rows.code, &mut spans, &mut verbatim);
    // Later spans that start further in are the inner ones.
    spans.sort_by_key(|s| s.inner.start);

    let mut new: Vec<String> = Vec::with_capacity(rows.len());
    for i in 0..rows.len() {
        let old = rows.indent(i).to_owned();
        let Some(p) = rows.first(i) else {
            let keep =
                !lines.contains(&i) || verbatim.iter().any(|v| inside(v, rows.lines[i].start));
            new.push(if keep { old } else { String::new() });
            continue;
        };
        if !lines.contains(&i) || verbatim.iter().any(|v| inside(v, rows.lines[i].start)) {
            new.push(old);
            continue;
        }
        let indent = line_indent(rows, &new, root, id, &spans, i, p);
        new.push(indent);
    }
    new
}

fn inside(r: &Range<usize>, p: usize) -> bool {
    r.start < p && p < r.end
}

fn line_indent(
    rows: &Rows<'_>,
    new: &[String],
    root: Node<'_>,
    id: &str,
    spans: &[Span],
    i: usize,
    p: usize,
) -> String {
    let deeper = |row: usize, levels: usize| format!("{}{}", new[row], rows.unit.repeat(levels));
    // Python comments belong to the block of the next statement.
    let p = if id == "python" {
        code_position(rows, i).unwrap_or(p)
    } else {
        p
    };
    let leaf = root.descendant_for_byte_range(p, p + 1).unwrap_or(root);
    if leaf.start_byte() < p
        && leaf.child_count() == 0
        && leaf.start_position().row < i
        && !matches!(leaf.kind(), "text" | "jsx_text")
    {
        // Inside a multi-line token such as a block comment.
        return rows.shifted(new, leaf.start_position().row, i);
    }
    if matches!(id, "c" | "c++") && rows.code[p..].starts_with('#') {
        return String::new();
    }
    if let Some(s) = spans
        .iter()
        .filter(|s| s.closed && s.inner.end == p && s.row < i)
        .min_by_key(|s| s.inner.start)
    {
        return new[s.row].clone();
    }
    let span = spans
        .iter()
        .rev()
        .find(|s| s.row < i && s.inner.start <= p && p < s.inner.end);
    let floor = span.map_or(0, |s| s.inner.start);
    let mut base = span.map_or_else(String::new, |s| deeper(s.row, s.levels));
    if leaf
        .parent()
        .is_some_and(|n| n.kind() == "access_specifier")
        || leaf.kind() == "access_specifier"
    {
        base = span.map_or_else(String::new, |s| new[s.row].clone());
    }
    let Some(started) = continued(leaf, id, i, p, floor) else {
        return base;
    };
    let row = started.start_position().row;
    if aligned(leaf, started, &rows.code[p..]) {
        new[row].clone()
    } else {
        deeper(row, 1)
    }
}

/// First code position at or after line `i`, skipping blank and comment lines.
fn code_position(rows: &Rows<'_>, i: usize) -> Option<usize> {
    if !rows.text(i).trim_start().starts_with('#') {
        return rows.first(i);
    }
    (i..rows.len())
        .find(|&j| {
            let t = rows.text(j).trim_start();
            !t.is_empty() && !t.starts_with('#')
        })
        .and_then(|j| rows.first(j))
}

/// The innermost construct that began on an earlier line at the same bracket
/// level and continues at `p`.
fn continued<'t>(leaf: Node<'t>, id: &str, i: usize, p: usize, floor: usize) -> Option<Node<'t>> {
    let mut cur = Some(leaf);
    while let Some(n) = cur {
        cur = n.parent();
        if n.start_byte() < floor || cur.is_none() {
            return None;
        }
        if n.start_byte() >= p || n.start_position().row >= i || n.child_count() == 0 {
            continue;
        }
        let kind = n.kind();
        if id == "html" {
            if matches!(kind, "start_tag" | "self_closing_tag") {
                return Some(n);
            }
            continue;
        }
        let sequence = matches!(
            kind,
            "block"
                | "statement_list"
                | "selectors"
                | "rule_set"
                | "ERROR"
                | "jsx_element"
                | "decorated_definition"
        ) || kind.starts_with("preproc_");
        if !sequence && !only_attributes_before(n, p) {
            return Some(n);
        }
    }
    None
}

/// Whether everything of `n` before `p` is attributes, annotations or
/// template parameters, which stand on lines of their own.
fn only_attributes_before(n: Node<'_>, p: usize) -> bool {
    let mut c = n.walk();
    n.children(&mut c)
        .take_while(|k| k.end_byte() <= p)
        .all(|k| {
            matches!(
                k.kind(),
                "modifiers"
                    | "annotation"
                    | "marker_annotation"
                    | "decorator"
                    | "attribute_item"
                    | "attribute_declaration"
                    | "attribute_specifier"
                    | "template_parameter_list"
                    | "template"
            )
        })
}

/// Whether a continuation line starts with a keyword or token that lines up
/// with the start of its construct (`else`, `done`, `{` on its own line, …).
fn aligned(leaf: Node<'_>, started: Node<'_>, rest: &str) -> bool {
    let word: &str = rest
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    if matches!(
        word,
        "else"
            | "elif"
            | "catch"
            | "except"
            | "finally"
            | "then"
            | "do"
            | "done"
            | "fi"
            | "esac"
            | "where"
            | "case"
            | "default"
    ) {
        // `case_item` of the shell is a pattern, not the keyword.
        return !leaf.is_named();
    }
    if word == "while" {
        return started.kind() == "do_statement";
    }
    rest.starts_with('{') || rest.starts_with("/>") || (rest.starts_with('>') && !leaf.is_named())
}

fn collect(
    n: Node<'_>,
    id: &str,
    code: &str,
    spans: &mut Vec<Span>,
    verbatim: &mut Vec<Range<usize>>,
) {
    let kind = n.kind();
    if kind.contains("string") || kind.starts_with("heredoc") || kind == "raw_text" {
        if n.start_position().row < n.end_position().row {
            verbatim.push(n.byte_range());
        }
        return;
    }
    let mut cursor = n.walk();
    let children: Vec<Node<'_>> = n.children(&mut cursor).collect();
    match kind {
        "element" | "jsx_element" => {
            element(n, &children, code, spans, verbatim);
        }
        "block" if id == "python" => {
            if let Some(parent) = n.parent() {
                spans.push(Span {
                    row: parent.start_position().row,
                    inner: n.byte_range(),
                    levels: 1,
                    closed: false,
                });
            }
        }
        _ => {}
    }
    // Pair the bracket tokens of this node.
    let go_switch = id == "go"
        && matches!(
            kind,
            "expression_switch_statement" | "type_switch_statement" | "select_statement"
        );
    let mut open: Vec<(char, Node<'_>)> = Vec::new();
    let mut push = |o: Node<'_>, end: usize, closed: bool| {
        spans.push(Span {
            row: o.start_position().row,
            inner: o.end_byte()..end,
            levels: usize::from(!go_switch),
            closed,
        });
    };
    for c in &children {
        if c.is_named() || c.byte_range().is_empty() {
            continue;
        }
        let token = c.kind();
        if let Some(close) = token.chars().next_back().and_then(closer) {
            open.push((close, *c));
        } else if let Some(first) = token.chars().next().filter(|c| "}])".contains(*c))
            && let Some(at) = open.iter().rposition(|(close, _)| *close == first)
        {
            let (_, o) = open[at];
            open.truncate(at);
            push(o, c.start_byte(), true);
        }
    }
    for (_, o) in open {
        push(o, n.end_byte(), false);
    }
    for c in children {
        collect(c, id, code, spans, verbatim);
    }
}

fn closer(open: char) -> Option<char> {
    Some(match open {
        '{' => '}',
        '[' => ']',
        '(' => ')',
        _ => return None,
    })
}

fn element(
    n: Node<'_>,
    children: &[Node<'_>],
    code: &str,
    spans: &mut Vec<Span>,
    verbatim: &mut Vec<Range<usize>>,
) {
    let Some(start) = children
        .iter()
        .find(|c| matches!(c.kind(), "start_tag" | "jsx_opening_element"))
    else {
        return;
    };
    // Void elements (`<br>`) and implied end tags open no level.
    let Some(end) = children
        .iter()
        .find(|c| matches!(c.kind(), "end_tag" | "jsx_closing_element"))
    else {
        return;
    };
    let inner = start.end_byte()..end.start_byte();
    let name: String = code[start.byte_range()]
        .trim_start_matches('<')
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    if start.kind() == "start_tag"
        && ["pre", "textarea"].contains(&name.to_ascii_lowercase().as_str())
    {
        // White space is content here, including before the end tag.
        verbatim.push(inner.start..inner.end + 1);
    }
    spans.push(Span {
        row: n.start_position().row,
        inner,
        levels: 1,
        closed: true,
    });
}

/// Keeps the previous line's indentation, one level deeper after an opening
/// bracket and back at the closing one.
fn by_brackets(rows: &Rows<'_>, lines: &Range<usize>) -> Vec<String> {
    let mut new: Vec<String> = Vec::with_capacity(rows.len());
    // Open brackets with the line that opened them.
    let mut open: Vec<(char, usize)> = Vec::new();
    let mut state = Lexer::Code;
    let mut previous: Option<usize> = None;
    let mut comment_row = 0;
    for i in 0..rows.len() {
        let text = rows.text(i).trim();
        let old = rows.indent(i).to_owned();
        let indent = if !lines.contains(&i) || state == Lexer::Raw {
            old
        } else if text.is_empty() {
            String::new()
        } else if state == Lexer::Comment {
            rows.shifted(&new, comment_row, i)
        } else {
            let leading = text.chars().take_while(|c| ")]}".contains(*c)).count();
            if leading > 0 {
                let at = open.len().saturating_sub(leading);
                open.get(at)
                    .map_or_else(String::new, |(_, r)| new[*r].clone())
            } else {
                let base = open
                    .last()
                    .map_or_else(String::new, |(_, r)| format!("{}{}", new[*r], rows.unit));
                let continues = previous.is_some_and(|p| {
                    let before = code_part(rows.text(p)).trim_end();
                    !before.is_empty()
                        && !before.ends_with([';', '{', '}', '(', '[', ',', ':', '>'])
                        && rows.indent(i).len() > rows.indent(p).len()
                });
                if continues {
                    format!("{base}{}", rows.unit)
                } else {
                    base
                }
            }
        };
        new.push(indent);
        let before = state;
        state = scan(text, state, i, &mut open);
        if state == Lexer::Comment && before != Lexer::Comment {
            comment_row = i;
        }
        if before == Lexer::Code && !code_part(text).trim().is_empty() {
            previous = Some(i);
        }
    }
    new
}

/// The part of a line before a line comment.
fn code_part(line: &str) -> &str {
    let t = line.trim_start();
    if t.starts_with(['#', '@']) || t.starts_with("/*") || t.starts_with('*') {
        return "";
    }
    line.split("//").next().unwrap_or(line)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lexer {
    Code,
    Comment,
    /// A `"""` string.
    Raw,
}

fn scan(text: &str, mut state: Lexer, row: usize, open: &mut Vec<(char, usize)>) -> Lexer {
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mut skip = c.len_utf8();
        match state {
            Lexer::Comment => {
                if rest.starts_with("*/") {
                    state = Lexer::Code;
                    skip = 2;
                }
            }
            Lexer::Raw => {
                if rest.starts_with("\"\"\"") {
                    state = Lexer::Code;
                    skip = 3;
                }
            }
            Lexer::Code => {
                if rest.starts_with("\"\"\"") {
                    state = Lexer::Raw;
                    skip = 3;
                } else if rest.starts_with("//") {
                    return state;
                } else if rest.starts_with("/*") {
                    state = Lexer::Comment;
                    skip = 2;
                } else if matches!(c, '"' | '\'' | '`') {
                    // An unpaired quote (an apostrophe) is ordinary text.
                    if let Some(end) = string_end(rest, c) {
                        skip = end;
                    }
                } else if let Some(close) = closer(c) {
                    open.push((close, row));
                } else if ")]}".contains(c)
                    && let Some(at) = open.iter().rposition(|(close, _)| *close == c)
                {
                    open.truncate(at);
                }
            }
        }
        rest = &rest[skip..];
    }
    state
}

/// Length of the string literal at the start of `text`.
fn string_end(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (i, c) in text.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(i + 1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::find_language;
    use super::*;
    use pretty_assertions::assert_eq;

    fn apply(lang: &str, code: &str, lines: Range<usize>) -> String {
        let edits = auto_indent(find_language(lang), code, lines, 4);
        let mut rows: Vec<String> = code.split('\n').map(str::to_owned).collect();
        for (i, indent) in edits {
            rows[i] = format!("{indent}{}", rows[i].trim_start_matches([' ', '\t']));
        }
        rows.join("\n")
    }

    /// Strips all indentation, re-indents and expects `code` back; a second
    /// run must not change anything.
    #[track_caller]
    fn restores(lang: &str, code: &str) {
        let flat: Vec<&str> = code.split('\n').map(str::trim_start).collect();
        let all = 0..flat.len();
        assert_eq!(apply(lang, &flat.join("\n"), all.clone()), code);
        assert_eq!(apply(lang, code, all), code, "stable");
    }

    #[test]
    fn rust() {
        restores(
            "rust",
            "#[test]\nfn a<T>(\n    x: T,\n) -> u8\nwhere\n    T: Copy,\n{\n    let y = foo(|z| {\n        z + 1\n    });\n    let v = it\n        .map(f)\n        .collect();\n    match y {\n        1 => 2,\n        _ => {\n            3\n        }\n    }\n    if a {\n        b();\n    } else {\n        c();\n    }\n}",
        );
    }

    #[test]
    fn javascript_and_typescript() {
        let js = "function a() {\n    if (x)\n        y();\n    else\n        z();\n    switch (k) {\n        case 1:\n            b();\n            break;\n        default:\n            c();\n    }\n    return p\n        .then((r) => {\n            r();\n        });\n}";
        restores("js", js);
        restores("ts", js);
        restores(
            "ts",
            "interface A {\n    b: string;\n}\nconst o = {\n    a: [\n        1,\n        2,\n    ],\n};",
        );
        restores(
            "tsx",
            "const a = (\n    <div\n        id=\"x\"\n    >\n        <b>t</b>\n        {n}\n    </div>\n);",
        );
    }

    #[test]
    fn c_family_java_and_go() {
        restores(
            "c",
            "#include <a.h>\nint main(void)\n{\n    for (;;) {\n        x();\n    }\n#ifdef A\n    y();\n#endif\n    return 0;\n}",
        );
        restores(
            "cpp",
            "template <typename T>\nclass A : public B {\npublic:\n    void f() {\n        g();\n    }\nprivate:\n    int x;\n};",
        );
        restores(
            "java",
            "class A {\n    @Override\n    public void f() {\n        if (a) {\n            b();\n        }\n    }\n}",
        );
        restores(
            "go",
            "func a() {\n    switch x {\n    case 1:\n        b()\n        c()\n    default:\n        d()\n    }\n}",
        );
    }

    #[test]
    fn data_markup_and_shell() {
        restores(
            "json",
            "{\n    \"a\": [\n        1,\n        {\n            \"b\": 2\n        }\n    ]\n}",
        );
        restores(
            "css",
            "a,\nb {\n    color: red;\n}\n@media x {\n    a {\n        b: c;\n    }\n}",
        );
        restores(
            "html",
            "<ul\n    class=\"a\"\n>\n    <li>\n        x\n        <br>\n        y\n    </li>\n</ul>",
        );
        restores(
            "bash",
            "f() {\n    if a; then\n        b\n    elif c; then\n        d\n    else\n        e\n    fi\n    for i in 1; do\n        g\n        h\n    done\n    case $x in\n        a)\n            i\n            ;;\n    esac\n}",
        );
    }

    #[test]
    fn python_normalizes_valid_code_only() {
        assert_eq!(
            apply(
                "py",
                "def a():\n  # c\n  if x:\n     b(\n  1)\n  else:\n     c\nd",
                0..8
            ),
            "def a():\n    # c\n    if x:\n        b(\n            1)\n    else:\n        c\nd"
        );
        let broken = "def a():\nif x:\nb";
        assert_eq!(apply("py", broken, 0..3), broken);
    }

    #[test]
    fn multi_line_strings_and_comments() {
        assert_eq!(
            apply("js", "{\n/*\n * a\n */\nlet s = `\n  x\n`;\n}", 0..8),
            "{\n    /*\n     * a\n     */\n    let s = `\n  x\n`;\n}"
        );
        let pre = "<div>\n<pre>\n a\n  b\n</pre>\n</div>";
        assert_eq!(
            apply("html", pre, 0..6),
            "<div>\n    <pre>\n a\n  b\n</pre>\n</div>"
        );
    }

    #[test]
    fn selected_lines_follow_the_lines_around_them() {
        assert_eq!(
            apply("rust", "  fn a() {\nb();\nc();\n  }", 1..2),
            "  fn a() {\n      b();\nc();\n  }"
        );
        assert_eq!(
            apply("rust", "fn a() {\nb();\n\tc();\n}", 0..4),
            "fn a() {\n\tb();\n\tc();\n}",
            "tabs are kept"
        );
    }

    #[test]
    fn incomplete_code_is_indented_as_far_as_it_goes() {
        assert_eq!(
            apply("rust", "fn a() {\nif b {\nc();", 0..3),
            "fn a() {\n    if b {\n        c();"
        );
    }

    #[test]
    fn languages_without_a_grammar_adjust_at_brackets() {
        restores(
            "kotlin",
            "class A {\n    // it's\n    fun f(\n        a: Int,\n    ) {\n        g(\"{\")\n    }\n}",
        );
        assert_eq!(
            apply("c#", "a {\nvar x = b\n   .c();\nd();\n}", 0..5),
            "a {\n    var x = b\n        .c();\n    d();\n}"
        );
        for (lang, code) in [
            ("yaml", "a:\n  b: 1"),
            ("ruby", "def a\n  b\nend"),
            ("text", " a"),
        ] {
            assert_eq!(apply(lang, code, 0..3), code);
        }
        assert_eq!(auto_indent(None, " a", 0..1, 4), Vec::new());
    }
}
