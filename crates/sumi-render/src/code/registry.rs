//! Code-block language registry and aliases
//! (`docs/design/editing.md#languages-aliases`, `#code-editing-surface`).
//!
//! Language values are interpreted only through this registry: an
//! identifier that is neither a registered name nor an alias has no
//! highlighting but stays editable. The info string itself is never
//! rewritten.

/// A registered code language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// Canonical identifier (lowercase), e.g. `javascript`, `c++`, `shell`.
    pub id: &'static str,
    /// Display name for the language picker.
    pub name: &'static str,
    /// Name of the syntect / two-face grammar that highlights it, or `None`
    /// when the grammar set has no mode for it (plain text).
    pub grammar: Option<&'static str>,
    /// Additional selectable names (lowercase).
    pub aliases: &'static [&'static str],
}

impl Language {
    /// All selectable names: the identifier followed by the aliases.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + use<> {
        std::iter::once(self.id).chain(self.aliases.iter().copied())
    }
}

macro_rules! languages {
    ($( $id:literal, $name:literal, $grammar:expr, [$($alias:literal),*]; )*) => {
        /// The registry, in picker order (plain text first, then by name).
        pub static LANGUAGES: &[Language] = &[
            $(Language { id: $id, name: $name, grammar: $grammar, aliases: &[$($alias),*] },)*
        ];
    };
}

// The fixed aliases of the specification come first in each alias list:
// js→javascript, ts→typescript, htmlmixed→html, sh/bash→shell, py→python,
// cpp/cc→c++, csharp/c#→c#, tex→latex, cmd/bat→batch, docker→dockerfile.
languages! {
    "text", "Plain Text", None, ["plain", "plaintext", "txt"];
    "actionscript", "ActionScript", Some("ActionScript"), ["as"];
    "ada", "Ada", Some("Ada"), [];
    "apache", "Apache Conf", Some("Apache Conf"), ["htaccess"];
    "applescript", "AppleScript", Some("AppleScript"), [];
    "asciidoc", "AsciiDoc", Some("AsciiDoc (Asciidoctor)"), ["adoc"];
    "assembly", "Assembly (x86-64)", Some("Assembly (x86_64)"), ["asm", "nasm"];
    "awk", "AWK", Some("AWK"), ["gawk"];
    "batch", "Batch", Some("Batch File"), ["cmd", "bat"];
    "bibtex", "BibTeX", Some("BibTeX"), ["bib"];
    "c", "C", Some("C"), [];
    "c#", "C#", Some("C#"), ["csharp", "cs"];
    "c++", "C++", Some("C++"), ["cpp", "cc"];
    "clojure", "Clojure", Some("Clojure"), ["clj", "cljs"];
    "cmake", "CMake", Some("CMake"), [];
    "coffeescript", "CoffeeScript", Some("CoffeeScript"), ["coffee"];
    "crontab", "Crontab", Some("Crontab"), ["cron"];
    "crystal", "Crystal", Some("Crystal"), [];
    "css", "CSS", Some("CSS"), [];
    "csv", "CSV", Some("Comma Separated Values"), ["tsv"];
    "d", "D", Some("D"), [];
    "dart", "Dart", Some("Dart"), [];
    "diff", "Diff", Some("Diff"), ["patch"];
    "dockerfile", "Dockerfile", Some("Dockerfile"), ["docker"];
    "dotenv", "DotENV", Some("DotENV"), [];
    "elixir", "Elixir", Some("Elixir"), ["ex"];
    "elm", "Elm", Some("Elm"), [];
    "erb", "ERB", Some("HTML (Rails)"), [];
    "erlang", "Erlang", Some("Erlang"), ["erl"];
    "f#", "F#", Some("F#"), ["fsharp", "fs"];
    "fish", "Fish", Some("Fish"), [];
    "fortran", "Fortran", Some("Fortran (Modern)"), ["f90"];
    "gitconfig", "Git Config", Some("Git Config"), [];
    "gitignore", "Git Ignore", Some("Git Ignore"), [];
    "glsl", "GLSL", Some("GLSL"), [];
    "go", "Go", Some("Go"), ["golang"];
    "graphql", "GraphQL", Some("GraphQL"), [];
    "graphviz", "Graphviz (DOT)", Some("Graphviz (DOT)"), ["dot"];
    "groff", "Groff", Some("Groff/troff"), [];
    "groovy", "Groovy", Some("Groovy"), ["gradle"];
    "haml", "Haml", Some("Ruby Haml"), [];
    "haskell", "Haskell", Some("Haskell"), ["hs"];
    "html", "HTML", Some("HTML"), ["htmlmixed", "htm", "xhtml"];
    "http", "HTTP", Some("HTTP Request and Response"), [];
    "ini", "INI", Some("INI"), ["cfg"];
    "java", "Java", Some("Java"), [];
    "javascript", "JavaScript", Some("JavaScript"), ["js", "jsx"];
    "jinja2", "Jinja", Some("Jinja2"), ["jinja"];
    "jq", "jq", Some("JQ"), [];
    "json", "JSON", Some("JSON"), ["jsonc"];
    "jsonnet", "Jsonnet", Some("jsonnet"), [];
    "julia", "Julia", Some("Julia"), ["jl"];
    "kotlin", "Kotlin", Some("Kotlin"), ["kt", "kts"];
    "latex", "LaTeX", Some("LaTeX"), ["tex"];
    "lean", "Lean", Some("Lean"), [];
    "less", "Less", Some("Less"), [];
    "lisp", "Lisp", Some("Lisp"), ["elisp", "emacs-lisp", "scheme"];
    "livescript", "LiveScript", Some("LiveScript"), ["ls"];
    "llvm", "LLVM IR", Some("LLVM"), [];
    "lua", "Lua", Some("Lua"), [];
    "makefile", "Makefile", Some("Makefile"), ["make"];
    "markdown", "Markdown", Some("Markdown"), ["md"];
    "matlab", "MATLAB", Some("MATLAB"), [];
    "nginx", "Nginx", Some("nginx"), [];
    "nim", "Nim", Some("Nim"), [];
    "ninja", "Ninja", Some("Ninja"), [];
    "nix", "Nix", Some("Nix"), [];
    "nsis", "NSIS", Some("NSIS"), [];
    "objective-c", "Objective-C", Some("Objective-C"), ["objc"];
    "objective-c++", "Objective-C++", Some("Objective-C++"), ["objc++"];
    "ocaml", "OCaml", Some("OCaml"), ["ml"];
    "org", "Org", Some("orgmode"), ["orgmode"];
    "pascal", "Pascal", Some("Pascal"), [];
    "perl", "Perl", Some("Perl"), ["pl"];
    "php", "PHP", Some("PHP"), [];
    // two-face excludes its PowerShell grammar from the fancy-regex build
    // that gpui-component uses, so PowerShell is selectable but plain text.
    "powershell", "PowerShell", None, ["ps1", "pwsh", "ps"];
    "properties", "Properties", Some("Java Properties"), [];
    "protobuf", "Protocol Buffers", Some("Protocol Buffer"), ["proto"];
    "puppet", "Puppet", Some("Puppet"), ["pp"];
    "purescript", "PureScript", Some("PureScript"), ["purs"];
    "python", "Python", Some("Python"), ["py", "python3"];
    "qml", "QML", Some("QML"), [];
    "r", "R", Some("R"), [];
    "racket", "Racket", Some("Racket"), ["rkt"];
    "regex", "Regular Expression", Some("Regular Expression"), ["regexp"];
    "restructuredtext", "reStructuredText", Some("reStructuredText"), ["rst"];
    "robotframework", "Robot Framework", Some("Robot Framework"), ["robot"];
    "ruby", "Ruby", Some("Ruby"), ["rb"];
    "rust", "Rust", Some("Rust"), ["rs"];
    "sass", "Sass", Some("Sass"), [];
    "scala", "Scala", Some("Scala"), ["sbt"];
    "scss", "SCSS", Some("SCSS"), [];
    "shell", "Shell", Some("Bourne Again Shell (bash)"), ["sh", "bash", "zsh"];
    "sml", "Standard ML", Some("SML"), [];
    "solidity", "Solidity", Some("Solidity"), ["sol"];
    "sql", "SQL", Some("SQL"), ["mysql", "postgresql", "plsql"];
    "stylus", "Stylus", Some("Stylus"), ["styl"];
    "svelte", "Svelte", Some("Svelte"), [];
    "swift", "Swift", Some("Swift"), [];
    "systemverilog", "SystemVerilog", Some("SystemVerilog"), ["sv"];
    "tcl", "Tcl", Some("Tcl"), [];
    "terraform", "Terraform", Some("Terraform"), ["tf", "hcl"];
    "toml", "TOML", Some("TOML"), [];
    "tsx", "TSX", Some("TypeScriptReact"), [];
    "twig", "Twig", Some("HTML (Twig)"), [];
    "typescript", "TypeScript", Some("TypeScript"), ["ts"];
    "verilog", "Verilog", Some("Verilog"), ["v"];
    "vim", "Vim Script", Some("VimL"), ["viml"];
    "vue", "Vue", Some("Vue Component"), [];
    "wgsl", "WGSL", Some("WGSL"), [];
    "xml", "XML", Some("XML"), ["xsl", "xslt", "svg"];
    "yaml", "YAML", Some("YAML"), ["yml"];
    "zig", "Zig", Some("Zig"), [];
}

/// The language token of a fence info string: its first whitespace-separated
/// word. Returns `None` for an empty info string.
#[must_use]
pub fn info_language(info: &str) -> Option<&str> {
    info.split_whitespace().next()
}

/// Looks up a language by identifier or alias, case-insensitively.
#[must_use]
pub fn find_language(token: &str) -> Option<&'static Language> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let lower = token.to_lowercase();
    LANGUAGES
        .iter()
        .find(|lang| lang.names().any(|n| n == lower))
}

/// Every selectable language name (identifiers and aliases), for the fence
/// language completion list.
pub fn selectable_names() -> impl Iterator<Item = &'static str> {
    LANGUAGES.iter().flat_map(Language::names)
}

/// Diagram renderers selected by the fence language
/// (`docs/design/rendering.md#syntax-entry-points-supported-set`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagramKind {
    /// `mermaid`.
    Mermaid,
    /// `sequence`.
    Sequence,
    /// `flow`.
    Flow,
}

/// What a fenced code block is rendered as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FenceKind {
    /// Code, with its registered language (`None`: no language or an
    /// unknown one; no highlighting, still editable).
    Code(Option<&'static Language>),
    /// A diagram (only while "Markdown → Diagrams" is on).
    Diagram(DiagramKind),
    /// Block math (only while "math in code blocks" is on).
    Math,
}

/// Switches that decide whether special fences leave the code renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FenceOptions {
    /// Preferences "Markdown → Diagrams" (off by default).
    pub diagrams: bool,
    /// Preferences "Math in code blocks" (off by default).
    pub code_math: bool,
}

/// Classifies a fence by its info string. Matching is case-insensitive; the
/// info string itself keeps its original form.
#[must_use]
pub fn classify_fence(info: &str, options: FenceOptions) -> FenceKind {
    let Some(token) = info_language(info) else {
        return FenceKind::Code(None);
    };
    let lower = token.to_lowercase();
    match lower.as_str() {
        "mermaid" if options.diagrams => FenceKind::Diagram(DiagramKind::Mermaid),
        "sequence" if options.diagrams => FenceKind::Diagram(DiagramKind::Sequence),
        "flow" if options.diagrams => FenceKind::Diagram(DiagramKind::Flow),
        "math" if options.code_math => FenceKind::Math,
        _ => FenceKind::Code(find_language(token)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn fixed_aliases() {
        for (alias, id) in [
            ("js", "javascript"),
            ("ts", "typescript"),
            ("htmlmixed", "html"),
            ("sh", "shell"),
            ("bash", "shell"),
            ("py", "python"),
            ("cpp", "c++"),
            ("cc", "c++"),
            ("csharp", "c#"),
            ("c#", "c#"),
            ("tex", "latex"),
            ("cmd", "batch"),
            ("bat", "batch"),
            ("docker", "dockerfile"),
        ] {
            assert_eq!(find_language(alias).map(|l| l.id), Some(id), "{alias}");
            let upper = alias.to_uppercase();
            assert_eq!(find_language(&upper).map(|l| l.id), Some(id), "{upper}");
        }
    }

    #[test]
    fn required_languages_are_registered() {
        for name in [
            "text",
            "json",
            "javascript",
            "typescript",
            "tsx",
            "html",
            "xml",
            "css",
            "scss",
            "less",
            "sql",
            "python",
            "java",
            "c",
            "c++",
            "c#",
            "go",
            "rust",
            "shell",
            "powershell",
            "batch",
            "yaml",
            "toml",
            "markdown",
            "latex",
            "ruby",
            "php",
            "swift",
            "kotlin",
            "lua",
            "r",
            "dockerfile",
            "diff",
        ] {
            assert!(find_language(name).is_some(), "{name}");
        }
    }

    #[test]
    fn names_are_unique_and_lowercase() {
        let mut seen = BTreeSet::new();
        for name in selectable_names() {
            assert_eq!(name, name.to_lowercase());
            assert!(seen.insert(name), "duplicate {name}");
        }
        // About 110 modes and about 190 selectable names.
        assert!(
            (105..=120).contains(&LANGUAGES.len()),
            "{}",
            LANGUAGES.len()
        );
        assert!((180..=215).contains(&seen.len()), "{}", seen.len());
    }

    #[test]
    fn unknown_languages_stay_code_without_language() {
        assert_eq!(find_language("brainfuck"), None);
        assert_eq!(
            classify_fence("brainfuck", FenceOptions::default()),
            FenceKind::Code(None)
        );
        assert_eq!(
            classify_fence("", FenceOptions::default()),
            FenceKind::Code(None)
        );
    }

    #[test]
    fn special_fences_follow_preferences() {
        let off = FenceOptions::default();
        let on = FenceOptions {
            diagrams: true,
            code_math: true,
        };
        assert_eq!(
            classify_fence("Mermaid", on),
            FenceKind::Diagram(DiagramKind::Mermaid)
        );
        assert_eq!(
            classify_fence("SEQUENCE x", on),
            FenceKind::Diagram(DiagramKind::Sequence)
        );
        assert_eq!(
            classify_fence("flow", on),
            FenceKind::Diagram(DiagramKind::Flow)
        );
        assert_eq!(classify_fence("math", on), FenceKind::Math);
        assert_eq!(classify_fence("mermaid", off), FenceKind::Code(None));
        assert_eq!(classify_fence("math", off), FenceKind::Code(None));
        assert!(matches!(
            classify_fence("Python {linenos}", off),
            FenceKind::Code(Some(l)) if l.id == "python"
        ));
    }
}
