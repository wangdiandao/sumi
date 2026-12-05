//! Code highlighting to token ranges with syntect + two-face
//! ([A5](../../../../docs/architecture.md#a5)).
//!
//! The grammar set is the same one the `gpui-component` highlighter loads
//! (`two_face::syntax::extra_newlines`, fancy-regex build). TextMate scopes are
//! mapped to the highlight names `gpui-component` themes define (`keyword`,
//! `string`, `comment`, …), so the editor colors tokens from the application
//! theme. The code area stores only text; highlights are a derived view
//! (`docs/design/editing.md#code-block-serialization`).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use super::registry::Language;

/// Deserialized once, on first use, and shared (R07: language capabilities
/// load on demand and stay cached).
static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// One highlighted token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    /// UTF-8 byte range in the code text.
    pub byte_range: Range<usize>,
    /// Theme highlight name (`keyword`, `string`, `comment`, …).
    pub key: &'static str,
}

/// Why highlighting produced no spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighlightOutcome {
    /// Finished.
    Done,
    /// The language has no grammar (plain text).
    NoGrammar,
    /// The cancellation check returned `true`; partial results are dropped.
    Cancelled,
}

fn grammar(language: &Language) -> Option<&'static SyntaxReference> {
    SYNTAXES.find_syntax_by_name(language.grammar?)
}

/// Whether `language` has a highlighting mode.
#[must_use]
pub fn has_grammar(language: &Language) -> bool {
    grammar(language).is_some()
}

/// Highlights `code`; spans are ordered, non-overlapping and merged when
/// adjacent with the same key. Unknown languages yield no spans.
#[must_use]
pub fn highlight(language: &Language, code: &str) -> Vec<HighlightSpan> {
    highlight_cancellable(language, code, || false).0
}

/// Like [`highlight`], but polls `is_cancelled` between lines so a stale task
/// stops early (`docs/design/rendering.md#committing-asynchronous-results`).
#[must_use]
pub fn highlight_cancellable(
    language: &Language,
    code: &str,
    is_cancelled: impl Fn() -> bool,
) -> (Vec<HighlightSpan>, HighlightOutcome) {
    let Some(syntax) = grammar(language) else {
        return (Vec::new(), HighlightOutcome::NoGrammar);
    };
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut names = HashMap::<Scope, Option<&'static str>>::new();
    let mut spans: Vec<HighlightSpan> = Vec::new();
    let mut offset = 0;

    let mut push = |range: Range<usize>, scopes: &ScopeStack, spans: &mut Vec<HighlightSpan>| {
        if range.is_empty() {
            return;
        }
        // The innermost scope that names something wins.
        let key = scopes
            .scopes
            .iter()
            .rev()
            .find_map(|s| *names.entry(*s).or_insert_with(|| semantic_name(*s)));
        if let Some(key) = key {
            match spans.last_mut() {
                Some(last) if last.byte_range.end == range.start && last.key == key => {
                    last.byte_range.end = range.end;
                }
                _ => spans.push(HighlightSpan {
                    byte_range: range,
                    key,
                }),
            }
        }
    };

    for line in LinesWithEndings::from(code) {
        if is_cancelled() {
            return (Vec::new(), HighlightOutcome::Cancelled);
        }
        // A line syntect cannot parse keeps the scopes it started with.
        if let Ok(ops) = parser.parse_line(line, &SYNTAXES) {
            let mut cursor = 0;
            for (index, op) in ops {
                push(offset + cursor..offset + index, &scopes, &mut spans);
                let _ = scopes.apply(&op);
                cursor = index;
            }
            push(offset + cursor..offset + line.len(), &scopes, &mut spans);
        }
        offset += line.len();
    }
    (spans, HighlightOutcome::Done)
}

/// The theme highlight name for a TextMate scope (same mapping as the
/// `gpui-component` syntect highlighter), or `None` to defer to an
/// enclosing scope.
fn semantic_name(scope: Scope) -> Option<&'static str> {
    let scope = scope.build_string();
    let is = |prefix: &str| {
        scope == prefix
            || scope
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    };
    let name = if is("punctuation.definition.string")
        || is("punctuation.definition.comment")
        || is("invalid")
        || is("meta")
        || is("source")
        || is("text")
    {
        return None;
    } else if is("comment.block.documentation") || is("comment.line.documentation") {
        "comment.doc"
    } else if is("comment") {
        "comment"
    } else if is("constant.character.escape") {
        "string.escape"
    } else if is("string.regexp") {
        "string.regex"
    } else if is("string") {
        "string"
    } else if is("constant.numeric") {
        "number"
    } else if is("constant.language.boolean") {
        "boolean"
    } else if is("constant") || is("support.constant") || is("entity.name.constant") {
        "constant"
    } else if is("keyword.operator") {
        "operator"
    } else if is("keyword.control.import") {
        "preproc"
    } else if is("keyword") || is("storage.modifier") {
        "keyword"
    } else if is("storage.type") {
        // `fn`, `class`, `let` are declarations; `int`, `bool` are types.
        if [
            "class",
            "enum",
            "function",
            "impl",
            "interface",
            "module",
            "namespace",
            "struct",
            "trait",
            "type",
            "let",
            "var",
            "const",
        ]
        .iter()
        .any(|w| scope.contains(w))
        {
            "keyword"
        } else {
            "type"
        }
    } else if is("entity.name.function") || is("support.function") || is("variable.function") {
        "function"
    } else if is("entity.name.type")
        || is("entity.name.class")
        || is("entity.name.struct")
        || is("entity.name.enum")
        || is("entity.name.trait")
        || is("entity.name.interface")
        || is("entity.other.inherited-class")
        || is("support.type")
        || is("support.class")
    {
        "type"
    } else if is("entity.name.tag") {
        "tag"
    } else if is("entity.other.attribute-name") {
        "attribute"
    } else if is("entity.name.label") {
        "label"
    } else if is("entity.name.section") || is("markup.heading") {
        "title"
    } else if is("variable.language") {
        "variable.special"
    } else if is("variable.other.member")
        || is("variable.other.property")
        || is("support.variable.property")
    {
        "property"
    } else if is("variable") {
        "variable"
    } else if is("markup.bold") {
        "emphasis.strong"
    } else if is("markup.italic") {
        "emphasis"
    } else if is("markup.underline.link") {
        "link_uri"
    } else if is("markup.raw") {
        "text.literal"
    } else if is("markup.list") {
        "punctuation.list_marker"
    } else if is("punctuation.section") || is("punctuation.definition.block") {
        "punctuation.bracket"
    } else if is("punctuation.separator") || is("punctuation.terminator") {
        "punctuation.delimiter"
    } else if is("punctuation") {
        "punctuation"
    } else {
        return None;
    };
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::super::registry::{LANGUAGES, find_language};
    use super::*;

    fn lang(id: &str) -> &'static Language {
        find_language(id).unwrap_or_else(|| panic!("{id}"))
    }

    fn keys<'a>(code: &'a str, spans: &[HighlightSpan]) -> Vec<(&'a str, &'static str)> {
        spans
            .iter()
            .map(|s| (&code[s.byte_range.clone()], s.key))
            .collect()
    }

    #[test]
    fn every_registered_grammar_exists() {
        for l in LANGUAGES {
            if l.grammar.is_some() {
                assert!(has_grammar(l), "{} -> {:?}", l.id, l.grammar);
            }
        }
        assert!(!has_grammar(lang("text")));
    }

    #[test]
    fn rust_tokens() {
        let code = "// hi\nfn main() { let s = \"x\"; 42 }\n";
        let k = keys(code, &highlight(lang("rs"), code));
        assert!(k.contains(&("// hi\n", "comment")), "{k:?}");
        assert!(k.contains(&("fn", "keyword")), "{k:?}");
        assert!(k.contains(&("\"x\"", "string")), "{k:?}");
        assert!(k.contains(&("42", "number")), "{k:?}");
    }

    #[test]
    fn ranges_are_utf8_byte_ranges_in_order() {
        let code = "s = \"图片\"  # 注释\nx = 1\n";
        let spans = highlight(lang("py"), code);
        let mut end = 0;
        for s in &spans {
            assert!(s.byte_range.start >= end && s.byte_range.end <= code.len());
            assert!(code.is_char_boundary(s.byte_range.start));
            end = s.byte_range.end;
        }
        let k = keys(code, &spans);
        assert!(k.contains(&("\"图片\"", "string")), "{k:?}");
        assert!(
            k.iter()
                .any(|(t, key)| *key == "comment" && t.contains("注释")),
            "{k:?}"
        );
    }

    #[test]
    fn plain_text_and_cancellation() {
        assert_eq!(
            highlight_cancellable(lang("powershell"), "Get-Item x", || false).1,
            HighlightOutcome::NoGrammar
        );
        let (spans, outcome) = highlight_cancellable(lang("js"), "let a = 1;", || true);
        assert!(spans.is_empty());
        assert_eq!(outcome, HighlightOutcome::Cancelled);
    }
}
