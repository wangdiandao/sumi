//! Pandoc detection, argument building and invocation
//! (`docs/design/export.md#export-flow`, `#pandoc-conversion-notes`,
//! `docs/design/workspace.md#import`, `docs/design/document.md#import-mapping`,
//! `#export-dialects`).
//!
//! Pandoc is not bundled and must be ≥ 2.0. It is always invoked with an
//! argument vector (no shell). Export writes Pandoc native to its stdin and
//! runs `pandoc -f native -s -o <output> -t <format>` plus format fields and
//! the user's extra arguments; the output goes to a staging file next to the
//! target that replaces the target only after the exit status was checked.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sumi_host::process::{self, ProcessError, ProcessOutput, ProcessRequest, Program};

use crate::cancel::CancelToken;
use crate::error::ExportError;
use crate::ir;
use crate::profile::{
    EolOption, FootnotePosition, HeadingStyleOption, PandocOptions, PandocTarget,
};
use crate::snapshot::{ExportSnapshot, NoRender};
use crate::write::Staging;

/// Default limit for one Pandoc run.
pub const PANDOC_TIMEOUT: Duration = Duration::from_secs(300);

/// Runs external processes; tests substitute a fake.
pub trait ProcessRunner {
    /// Runs `request` until it exits, times out or `cancel` fires.
    ///
    /// # Errors
    ///
    /// See [`process::run`].
    fn run(
        &self,
        request: &ProcessRequest,
        cancel: &CancelToken,
    ) -> Result<ProcessOutput, ProcessError>;
}

/// Runs processes through `sumi-host`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRunner;

impl ProcessRunner for SystemRunner {
    fn run(
        &self,
        request: &ProcessRequest,
        cancel: &CancelToken,
    ) -> Result<ProcessOutput, ProcessError> {
        process::run(request, &|| cancel.is_cancelled())
    }
}

/// A Pandoc version (`2.19.2` → `[2, 19, 2]`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PandocVersion(Vec<u32>);

impl PandocVersion {
    /// From components.
    #[must_use]
    pub fn new(parts: &[u32]) -> Self {
        let mut v = parts.to_vec();
        while v.len() > 1 && v.last() == Some(&0) {
            v.pop();
        }
        Self(v)
    }

    /// Minimum supported version (2.0).
    #[must_use]
    pub fn minimum() -> Self {
        Self::new(&[2])
    }

    /// Parses the first line of `pandoc --version` (`pandoc 3.1.9`,
    /// `pandoc.exe 2.19.2`).
    #[must_use]
    pub fn parse_version_output(output: &str) -> Option<Self> {
        let line = output.lines().next()?;
        let word = line
            .split_whitespace()
            .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
        let parts: Vec<u32> = word
            .split('.')
            .map_while(|p| {
                let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().ok()
            })
            .collect();
        (!parts.is_empty()).then(|| Self::new(&parts))
    }

    /// Whether this version is at least `parts`.
    #[must_use]
    pub fn at_least(&self, parts: &[u32]) -> bool {
        *self >= Self::new(parts)
    }
}

impl std::fmt::Display for PandocVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s: Vec<String> = self.0.iter().map(u32::to_string).collect();
        f.write_str(&s.join("."))
    }
}

/// A detected Pandoc installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pandoc {
    /// Executable.
    pub path: PathBuf,
    /// Version.
    pub version: PandocVersion,
}

/// Default install locations checked after `PATH` (GUI apps on macOS do
/// not inherit the shell `PATH`).
#[must_use]
pub fn default_locations() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join("Pandoc").join("pandoc.exe"));
        }
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(pf) = std::env::var_os(var) {
                v.push(PathBuf::from(pf).join("Pandoc").join("pandoc.exe"));
            }
        }
    } else {
        v.push(PathBuf::from("/usr/local/bin/pandoc"));
        v.push(PathBuf::from("/opt/homebrew/bin/pandoc"));
        v.push(PathBuf::from("/usr/bin/pandoc"));
    }
    v
}

/// Detects Pandoc: the configured path when set, else `PATH`, else the
/// [default locations](default_locations). Runs `--version` and requires
/// ≥ 2.0.
///
/// # Errors
///
/// [`ExportError::PandocMissing`] (prompt to install) or
/// [`ExportError::PandocTooOld`].
pub fn detect(
    configured: Option<&Path>,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
) -> Result<Pandoc, ExportError> {
    let candidates: Vec<PathBuf> = match configured {
        Some(p) if !p.as_os_str().is_empty() => vec![p.to_path_buf()],
        _ => process::find_on_path("pandoc")
            .into_iter()
            .chain(default_locations().into_iter().filter(|p| p.is_file()))
            .collect(),
    };
    let mut too_old = None;
    for path in candidates {
        let req = ProcessRequest::new(
            Program::Exec {
                program: path.clone(),
                args: vec!["--version".into()],
            },
            Duration::from_secs(20),
        );
        let out = match runner.run(&req, cancel) {
            Ok(o) if o.success => o,
            Ok(_) | Err(ProcessError::NotFound(_) | ProcessError::Io(_)) => continue,
            Err(ProcessError::Cancelled) => return Err(ExportError::Cancelled),
            Err(e) => return Err(e.into()),
        };
        let Some(version) = PandocVersion::parse_version_output(&out.stdout_text()) else {
            continue;
        };
        if version < PandocVersion::minimum() {
            too_old = Some(version);
            continue;
        }
        return Ok(Pandoc { path, version });
    }
    match too_old {
        Some(v) => Err(ExportError::PandocTooOld(v.to_string())),
        None => Err(ExportError::PandocMissing),
    }
}

/// Splits "Extra arguments" like a command line: whitespace separates
/// words, single and double quotes group, a backslash escapes the next
/// character inside double quotes or unquoted (except before a non-special
/// character on Windows paths, where it is kept).
///
/// # Errors
///
/// An unterminated quote.
pub fn split_args(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => cur.push(ch),
                        None => return Err("unterminated quote".into()),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') if matches!(chars.peek(), Some('"' | '\\')) => {
                            if let Some(n) = chars.next() {
                                cur.push(n);
                            }
                        }
                        Some(ch) => cur.push(ch),
                        None => return Err("unterminated quote".into()),
                    }
                }
            }
            '\\' if matches!(chars.peek(), Some('"' | '\'' | ' ')) => {
                in_word = true;
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            _ => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

/// Builds the Pandoc arguments for an export to `output`:
/// `-f native -s -o <output> -t <writer>`, then the format fields, then the
/// extra arguments.
///
/// # Errors
///
/// [`ExportError::InvalidProfile`] for an empty writer or unbalanced quotes
/// in the extra arguments.
pub fn export_args(
    options: &PandocOptions,
    output: &Path,
    version: &PandocVersion,
) -> Result<Vec<OsString>, ExportError> {
    let writer = options.target.writer();
    if writer.is_empty() {
        return Err(ExportError::InvalidProfile("writer".into()));
    }
    let mut a: Vec<OsString> = vec![
        "-f".into(),
        "native".into(),
        "-s".into(),
        "-o".into(),
        output.as_os_str().to_owned(),
        "-t".into(),
        writer.into(),
    ];
    let mut opt = |name: &str, value: &str| {
        if !value.trim().is_empty() {
            a.push(format!("--{name}={}", value.trim()).into());
        }
    };
    match &options.target {
        PandocTarget::Docx { reference_doc } => opt("reference-doc", reference_doc),
        PandocTarget::Odt { template } => opt("reference-doc", template),
        PandocTarget::Epub { css, chapter_level } => {
            opt("css", css);
            let flag = if version.at_least(&[3]) {
                "split-level"
            } else {
                "epub-chapter-level"
            };
            opt(flag, &chapter_level.to_string());
        }
        PandocTarget::PdfLatex {
            engine,
            template,
            author,
        } => {
            opt("pdf-engine", engine);
            opt("template", template);
            if !author.trim().is_empty() {
                a.push("-M".into());
                a.push(format!("author={}", author.trim()).into());
            }
        }
        PandocTarget::Markdown(m) => {
            if m.hard_wrap {
                opt("wrap", "auto");
                opt("columns", &m.columns.to_string());
            } else {
                opt("wrap", "none");
            }
            opt(
                "eol",
                match m.line_ending {
                    EolOption::Native => "native",
                    EolOption::Lf => "lf",
                    EolOption::Crlf => "crlf",
                },
            );
            opt("tab-stop", &m.indentation.to_string());
            if m.ascii_only {
                a.push("--ascii".into());
            }
            if m.reference_links {
                a.push("--reference-links".into());
            }
            a.push(
                format!(
                    "--reference-location={}",
                    match m.footnote_position {
                        FootnotePosition::Document => "document",
                        FootnotePosition::Section => "section",
                        FootnotePosition::Block => "block",
                    }
                )
                .into(),
            );
            let setext = m.heading_style == HeadingStyleOption::Setext;
            if version.at_least(&[2, 11, 2]) {
                a.push(
                    format!(
                        "--markdown-headings={}",
                        if setext { "setext" } else { "atx" }
                    )
                    .into(),
                );
            } else if !setext {
                a.push("--atx-headers".into());
            }
            if m.webtex {
                a.push("--webtex".into());
            }
        }
        PandocTarget::Rtf
        | PandocTarget::Latex
        | PandocTarget::MediaWiki
        | PandocTarget::Rst
        | PandocTarget::Textile
        | PandocTarget::Opml
        | PandocTarget::Native
        | PandocTarget::Generic { .. } => {}
    }
    let extra = split_args(&options.extra_args).map_err(ExportError::InvalidProfile)?;
    a.extend(extra.into_iter().map(OsString::from));
    Ok(a)
}

/// A Pandoc export request.
#[derive(Debug)]
pub struct PandocExport<'a> {
    /// Detected Pandoc.
    pub pandoc: &'a Pandoc,
    /// Profile fields.
    pub options: &'a PandocOptions,
    /// Snapshot to convert.
    pub snapshot: &'a ExportSnapshot,
    /// Keep single line breaks.
    pub preserve_single_newline: bool,
    /// Final target.
    pub target: &'a Path,
    /// Timeout.
    pub timeout: Duration,
}

/// Result of a successful external conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionOutput {
    /// The target written.
    pub target: PathBuf,
    /// Standard output (shown on request).
    pub stdout: String,
    /// Error output (warnings are shown even on success).
    pub stderr: String,
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Exports with Pandoc: native on stdin, output to a staging file, exit
/// status checked, then the staging file atomically replaces the target.
///
/// # Errors
///
/// [`ExportError::CommandFailed`] with Pandoc's error output for a
/// non-zero exit, [`ExportError::NoOutput`] for an empty output, process,
/// write and cancellation errors. The existing target is untouched on
/// every error.
pub fn export(
    request: &PandocExport<'_>,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
) -> Result<ConversionOutput, ExportError> {
    cancel.check()?;
    let doc = ir::build(
        request.snapshot,
        &NoRender,
        ir::IrOptions {
            preserve_single_newline: request.preserve_single_newline,
        },
    );
    let author = request.snapshot.author().map(str::to_owned);
    let native = crate::native::write(&doc, author.as_deref(), &request.pandoc.version);
    let target = absolute(request.target);
    let staging = Staging::new(&target)?;
    let args = export_args(request.options, staging.path(), &request.pandoc.version)?;
    let mut req = ProcessRequest::new(
        Program::Exec {
            program: request.pandoc.path.clone(),
            args,
        },
        request.timeout,
    );
    req.stdin = Some(native.into_bytes());
    // Relative image paths resolve against the document directory.
    req.cwd = request.snapshot.base_dir().map(Path::to_path_buf);
    let out = runner.run(&req, cancel).map_err(|e| match e {
        ProcessError::Cancelled => ExportError::Cancelled,
        e => e.into(),
    })?;
    finish(out, staging, cancel)
}

fn finish(
    out: ProcessOutput,
    staging: Staging,
    cancel: &CancelToken,
) -> Result<ConversionOutput, ExportError> {
    if !out.success {
        return Err(ExportError::CommandFailed {
            code: out.code,
            stderr: out.stderr_text(),
            stdout: out.stdout_text(),
        });
    }
    if staging.is_empty()? {
        return Err(ExportError::NoOutput {
            stderr: out.stderr_text(),
        });
    }
    let target = staging.promote(cancel)?;
    Ok(ConversionOutput {
        target,
        stdout: out.stdout_text(),
        stderr: out.stderr_text(),
    })
}

/// Importable formats (`docs/design/workspace.md#import`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    /// Word.
    Docx,
    /// RTF.
    Rtf,
    /// TeX / LaTeX.
    Latex,
    /// reStructuredText.
    Rst,
    /// Org-mode.
    Org,
    /// MediaWiki.
    MediaWiki,
    /// DokuWiki.
    DokuWiki,
    /// Epub.
    Epub,
    /// Textile.
    Textile,
    /// OPML.
    Opml,
}

impl ImportFormat {
    /// Detects the format from the file extension (case-insensitive).
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        Some(match ext.as_str() {
            "docx" => Self::Docx,
            "rtf" => Self::Rtf,
            "tex" | "latex" | "ltx" => Self::Latex,
            "rst" | "rest" => Self::Rst,
            "org" => Self::Org,
            "wiki" | "mediawiki" => Self::MediaWiki,
            "dokuwiki" => Self::DokuWiki,
            "epub" => Self::Epub,
            "textile" => Self::Textile,
            "opml" => Self::Opml,
            _ => return None,
        })
    }

    /// Pandoc reader name.
    #[must_use]
    pub fn reader(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Rtf => "rtf",
            Self::Latex => "latex",
            Self::Rst => "rst",
            Self::Org => "org",
            Self::MediaWiki => "mediawiki",
            Self::DokuWiki => "dokuwiki",
            Self::Epub => "epub",
            Self::Textile => "textile",
            Self::Opml => "opml",
        }
    }

    /// Whether importing extracts embedded media.
    #[must_use]
    pub fn has_media(self) -> bool {
        matches!(self, Self::Docx | Self::Epub)
    }
}

/// Pandoc writer used for import results: GitHub-Flavored Markdown (pipe
/// tables, strikethrough, task lists, raw HTML), the closest Pandoc writer
/// to Sumi's dialect that exists in every Pandoc ≥ 2.0.
pub const IMPORT_WRITER: &str = "gfm";

/// Arguments for importing `input` into Markdown written to `output`.
#[must_use]
pub fn import_args(
    format: ImportFormat,
    input: &Path,
    output: &Path,
    media_dir: Option<&Path>,
) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec![
        "-f".into(),
        format.reader().into(),
        "-t".into(),
        IMPORT_WRITER.into(),
        "--wrap=none".into(),
        "-o".into(),
        output.as_os_str().to_owned(),
    ];
    if let Some(dir) = media_dir.filter(|_| format.has_media()) {
        let mut s = OsString::from("--extract-media=");
        s.push(dir.as_os_str());
        a.push(s);
    }
    a.push(input.as_os_str().to_owned());
    a
}

/// Result of an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOutput {
    /// LF-normalized Markdown text for the new (or blank untitled) document.
    pub markdown: String,
    /// Pandoc warnings.
    pub stderr: String,
}

/// Imports `input` through Pandoc. The input file is never modified; the
/// caller puts the text into the blank untitled document or a new window.
///
/// # Errors
///
/// [`ExportError::UnsupportedImport`], [`ExportError::CommandFailed`],
/// process and cancellation errors.
pub fn import(
    pandoc: &Pandoc,
    input: &Path,
    media_dir: Option<&Path>,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
    timeout: Duration,
) -> Result<ImportOutput, ExportError> {
    cancel.check()?;
    let format = ImportFormat::from_path(input)
        .ok_or_else(|| ExportError::UnsupportedImport(input.display().to_string()))?;
    let tmp = tempfile::Builder::new()
        .prefix("sumi-import-")
        .suffix(".md")
        .tempfile()
        .map_err(|e| ExportError::Write {
            path: std::env::temp_dir(),
            source: e,
        })?;
    let input_abs = absolute(input);
    let req = ProcessRequest::new(
        Program::Exec {
            program: pandoc.path.clone(),
            args: import_args(format, &input_abs, tmp.path(), media_dir),
        },
        timeout,
    );
    let out = runner.run(&req, cancel).map_err(|e| match e {
        ProcessError::Cancelled => ExportError::Cancelled,
        e => e.into(),
    })?;
    if !out.success {
        return Err(ExportError::CommandFailed {
            code: out.code,
            stderr: out.stderr_text(),
            stdout: out.stdout_text(),
        });
    }
    cancel.check()?;
    let bytes = std::fs::read(tmp.path()).map_err(|e| ExportError::Read {
        path: tmp.path().to_path_buf(),
        source: e,
    })?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    Ok(ImportOutput {
        markdown: text,
        stderr: out.stderr_text(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::profile::{MarkdownDialect, MarkdownOptions, ProfileFormat, ProfileTemplate};
    use pretty_assertions::assert_eq;
    use std::cell::RefCell;

    type Respond = Box<dyn Fn(&ProcessRequest) -> Result<ProcessOutput, ProcessError>>;

    /// A fake runner: records requests and plays a scripted response.
    pub(crate) struct Fake {
        pub requests: RefCell<Vec<ProcessRequest>>,
        pub respond: Respond,
    }

    impl ProcessRunner for Fake {
        fn run(
            &self,
            request: &ProcessRequest,
            _cancel: &CancelToken,
        ) -> Result<ProcessOutput, ProcessError> {
            self.requests.borrow_mut().push(request.clone());
            (self.respond)(request)
        }
    }

    pub(crate) fn ok(stdout: &str) -> ProcessOutput {
        ProcessOutput {
            code: Some(0),
            success: true,
            stdout: stdout.as_bytes().to_vec(),
            stderr: Vec::new(),
            truncated: false,
        }
    }

    fn args(r: &ProcessRequest) -> Vec<String> {
        match &r.program {
            Program::Exec { args, .. } => args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            Program::Shell(s) => vec![s.clone()],
        }
    }

    /// Writes `bytes` to the `-o` argument.
    fn write_output(r: &ProcessRequest, bytes: &[u8]) {
        let a = args(r);
        if let Some(i) = a.iter().position(|x| x == "-o") {
            let _ = std::fs::write(&a[i + 1], bytes);
        }
    }

    #[test]
    fn parses_versions() {
        let v = |s| PandocVersion::parse_version_output(s);
        assert_eq!(
            v("pandoc 3.1.9\nFeatures: +server"),
            Some(PandocVersion::new(&[3, 1, 9]))
        );
        assert_eq!(
            v("pandoc.exe 2.19.2"),
            Some(PandocVersion::new(&[2, 19, 2]))
        );
        assert_eq!(v("pandoc 2.0"), Some(PandocVersion::new(&[2])));
        assert_eq!(v("nonsense"), None);
        assert!(PandocVersion::new(&[1, 19, 2]) < PandocVersion::minimum());
        assert!(PandocVersion::new(&[2, 11, 2]).at_least(&[2, 11, 2]));
        assert!(!PandocVersion::new(&[2, 11]).at_least(&[2, 11, 2]));
        assert_eq!(PandocVersion::new(&[3, 1, 0]).to_string(), "3.1");
    }

    #[test]
    fn x06_detection_prompts_when_missing_or_old() {
        let missing = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| Err(ProcessError::NotFound("pandoc".into()))),
        };
        let c = CancelToken::new();
        assert!(matches!(
            detect(Some(Path::new("/x/pandoc")), &missing, &c),
            Err(ExportError::PandocMissing)
        ));
        let old = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| Ok(ok("pandoc 1.19.2.1\n"))),
        };
        assert!(matches!(
            detect(Some(Path::new("/x/pandoc")), &old, &c),
            Err(ExportError::PandocTooOld(v)) if v == "1.19.2.1"
        ));
        let good = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| Ok(ok("pandoc 3.1.9\n"))),
        };
        let p = detect(Some(Path::new("/x/pandoc")), &good, &c).map_err(|e| e.to_string());
        assert_eq!(
            p,
            Ok(Pandoc {
                path: "/x/pandoc".into(),
                version: PandocVersion::new(&[3, 1, 9])
            })
        );
        assert_eq!(args(&good.requests.borrow()[0]), ["--version"]);
    }

    #[test]
    fn splits_extra_args() {
        assert_eq!(
            split_args(r#"--toc  -V "geometry:margin=1in" --metadata='title=A B' C:\x\y.docx"#),
            Ok(vec![
                "--toc".to_owned(),
                "-V".into(),
                "geometry:margin=1in".into(),
                "--metadata=title=A B".into(),
                r"C:\x\y.docx".into()
            ])
        );
        assert_eq!(split_args(""), Ok(vec![]));
        assert!(split_args("\"open").is_err());
    }

    fn opts(t: ProfileTemplate, extra: &str) -> PandocOptions {
        let ProfileFormat::Pandoc(mut p) = t.format() else {
            panic!()
        };
        p.extra_args = extra.into();
        p
    }

    #[test]
    fn x06_export_arguments() -> Result<(), ExportError> {
        let v3 = PandocVersion::new(&[3, 1]);
        let out = Path::new("out.docx");
        let s = |v: Vec<OsString>| -> Vec<String> {
            v.into_iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let mut docx = opts(ProfileTemplate::Docx, "--toc -V x=\"a b\"");
        if let PandocTarget::Docx { reference_doc } = &mut docx.target {
            *reference_doc = "ref.docx".into();
        }
        assert_eq!(
            s(export_args(&docx, out, &v3)?),
            [
                "-f",
                "native",
                "-s",
                "-o",
                "out.docx",
                "-t",
                "docx",
                "--reference-doc=ref.docx",
                "--toc",
                "-V",
                "x=a b"
            ]
        );
        let epub = opts(ProfileTemplate::Epub, "");
        assert!(s(export_args(&epub, out, &v3)?).contains(&"--split-level=3".to_owned()));
        assert!(
            s(export_args(&epub, out, &PandocVersion::new(&[2, 19]))?)
                .contains(&"--epub-chapter-level=3".to_owned())
        );
        let md = PandocOptions {
            target: PandocTarget::Markdown(MarkdownOptions {
                dialect: MarkdownDialect::Gfm,
                hard_wrap: true,
                ascii_only: true,
                reference_links: true,
                webtex: true,
                ..MarkdownOptions::default()
            }),
            extra_args: String::new(),
        };
        assert_eq!(
            s(export_args(&md, out, &v3)?)[6..],
            [
                "gfm",
                "--wrap=auto",
                "--columns=130",
                "--eol=native",
                "--tab-stop=4",
                "--ascii",
                "--reference-links",
                "--reference-location=document",
                "--markdown-headings=atx",
                "--webtex"
            ]
        );
        let md_old = s(export_args(&md, out, &PandocVersion::new(&[2, 5]))?);
        assert!(md_old.contains(&"--atx-headers".to_owned()));
        let pdf = PandocOptions {
            target: PandocTarget::PdfLatex {
                engine: "xelatex".into(),
                template: String::new(),
                author: "Ann".into(),
            },
            extra_args: String::new(),
        };
        assert_eq!(
            s(export_args(&pdf, Path::new("o.pdf"), &v3)?)[5..],
            ["-t", "latex", "--pdf-engine=xelatex", "-M", "author=Ann"]
        );
        let bad = opts(ProfileTemplate::Generic, "");
        assert!(matches!(
            export_args(&bad, out, &v3),
            Err(ExportError::InvalidProfile(_))
        ));
        Ok(())
    }

    fn pandoc() -> Pandoc {
        Pandoc {
            path: "pandoc".into(),
            version: PandocVersion::new(&[3, 1]),
        }
    }

    #[test]
    fn x06_export_runs_and_promotes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("a.docx");
        let fake = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|r| {
                write_output(r, b"DOCX");
                Ok(ok(""))
            }),
        };
        let snap = crate::ir::tests::snap("# A\n\nb\n");
        let o = opts(ProfileTemplate::Docx, "");
        let out = export(
            &PandocExport {
                pandoc: &pandoc(),
                options: &o,
                snapshot: &snap,
                preserve_single_newline: true,
                target: &target,
                timeout: PANDOC_TIMEOUT,
            },
            &fake,
            &CancelToken::new(),
        )?;
        assert_eq!(out.target, std::path::absolute(&target)?);
        assert_eq!(std::fs::read(&target)?, b"DOCX");
        let req = &fake.requests.borrow()[0];
        let stdin = String::from_utf8(req.stdin.clone().unwrap_or_default())?;
        assert!(stdin.starts_with("Pandoc (Meta"), "{stdin}");
        assert!(stdin.contains("Header 1 (\"a\",[],[]) [Str \"A\"]"));
        Ok(())
    }

    #[test]
    fn x09_failed_conversion_keeps_old_target() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("a.docx");
        std::fs::write(&target, b"OLD")?;
        let snap = crate::ir::tests::snap("x");
        let o = opts(ProfileTemplate::Docx, "");
        let run = |fake: &Fake| {
            export(
                &PandocExport {
                    pandoc: &pandoc(),
                    options: &o,
                    snapshot: &snap,
                    preserve_single_newline: true,
                    target: &target,
                    timeout: PANDOC_TIMEOUT,
                },
                fake,
                &CancelToken::new(),
            )
        };
        // Non-zero exit with partial output: error shown, target untouched.
        let failing = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|r| {
                write_output(r, b"PARTIAL");
                Ok(ProcessOutput {
                    code: Some(64),
                    success: false,
                    stdout: vec![],
                    stderr: b"Unknown option --bad".to_vec(),
                    truncated: false,
                })
            }),
        };
        match run(&failing) {
            Err(ExportError::CommandFailed { code, stderr, .. }) => {
                assert_eq!(code, Some(64));
                assert_eq!(stderr, "Unknown option --bad");
            }
            other => panic!("{other:?}"),
        }
        // Success status but no output.
        let empty = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| Ok(ok(""))),
        };
        assert!(matches!(run(&empty), Err(ExportError::NoOutput { .. })));
        // Timeout.
        let slow = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| Err(ProcessError::TimedOut { stderr: vec![] })),
        };
        assert!(matches!(run(&slow), Err(ExportError::Process(_))));
        assert_eq!(std::fs::read(&target)?, b"OLD");
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn x06_import_arguments_and_result() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(
            ImportFormat::from_path(Path::new("a.DOCX")),
            Some(ImportFormat::Docx)
        );
        assert_eq!(ImportFormat::from_path(Path::new("a.md")), None);
        let a: Vec<String> = import_args(
            ImportFormat::Docx,
            Path::new("in.docx"),
            Path::new("o.md"),
            Some(Path::new("media")),
        )
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
        assert_eq!(
            a,
            [
                "-f",
                "docx",
                "-t",
                "gfm",
                "--wrap=none",
                "-o",
                "o.md",
                "--extract-media=media",
                "in.docx"
            ]
        );
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("in.rst");
        std::fs::write(&input, b"Title\n=====\n")?;
        let fake = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|r| {
                write_output(r, b"# Title\r\n");
                Ok(ok(""))
            }),
        };
        let out = import(
            &pandoc(),
            &input,
            None,
            &fake,
            &CancelToken::new(),
            PANDOC_TIMEOUT,
        )?;
        assert_eq!(out.markdown, "# Title\n");
        assert_eq!(std::fs::read(&input)?, b"Title\n=====\n", "input untouched");
        assert!(matches!(
            import(
                &pandoc(),
                Path::new("x.md"),
                None,
                &fake,
                &CancelToken::new(),
                PANDOC_TIMEOUT
            ),
            Err(ExportError::UnsupportedImport(_))
        ));
        Ok(())
    }

    /// Real Pandoc round trip; skipped (and says so) without Pandoc ≥ 2.0.
    #[test]
    fn x06_real_pandoc_when_installed() -> Result<(), Box<dyn std::error::Error>> {
        let c = CancelToken::new();
        let Ok(p) = detect(None, &SystemRunner, &c) else {
            eprintln!("SKIPPED x06_real_pandoc_when_installed: Pandoc >= 2.0 not installed");
            return Ok(());
        };
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("out.html");
        let snap = crate::ir::tests::snap(
            "# Title 墨\n\n- [x] a\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n\nx[^1] $y$\n\n[^1]: note\n",
        );
        let o = PandocOptions {
            target: PandocTarget::Generic {
                writer: "html".into(),
                extension: "html".into(),
            },
            extra_args: String::new(),
        };
        export(
            &PandocExport {
                pandoc: &p,
                options: &o,
                snapshot: &snap,
                preserve_single_newline: true,
                target: &target,
                timeout: PANDOC_TIMEOUT,
            },
            &SystemRunner,
            &c,
        )?;
        let html = std::fs::read_to_string(&target)?;
        assert!(html.contains("Title 墨"), "{html}");
        assert!(html.contains("<table"));
        // Every default user profile converts, and the docx imports back.
        for p_id in [
            "docx",
            "odt",
            "rtf",
            "epub",
            "latex",
            "mediawiki",
            "rst",
            "textile",
            "opml",
        ] {
            let settings = crate::profile::ExportSettings::default();
            let Some(crate::profile::ProfileFormat::Pandoc(o)) =
                settings.profile(p_id).map(|x| &x.format)
            else {
                panic!("{p_id}")
            };
            let t = dir.path().join(format!("out.{}", o.target.extension()));
            export(
                &PandocExport {
                    pandoc: &p,
                    options: o,
                    snapshot: &snap,
                    preserve_single_newline: true,
                    target: &t,
                    timeout: PANDOC_TIMEOUT,
                },
                &SystemRunner,
                &c,
            )
            .map_err(|e| format!("{p_id}: {e:?}"))?;
            assert!(std::fs::metadata(&t)?.len() > 0, "{p_id}");
        }
        // Every Markdown dialect with every option switched on.
        for dialect in MarkdownDialect::ALL {
            let o = PandocOptions {
                target: PandocTarget::Markdown(MarkdownOptions {
                    dialect,
                    hard_wrap: true,
                    columns: 40,
                    line_ending: EolOption::Lf,
                    indentation: 2,
                    ascii_only: true,
                    reference_links: true,
                    footnote_position: FootnotePosition::Section,
                    heading_style: HeadingStyleOption::Setext,
                    webtex: true,
                }),
                extra_args: "--toc".into(),
            };
            let t = dir.path().join(format!("md-{}.md", dialect.pandoc_name()));
            export(
                &PandocExport {
                    pandoc: &p,
                    options: &o,
                    snapshot: &snap,
                    preserve_single_newline: true,
                    target: &t,
                    timeout: PANDOC_TIMEOUT,
                },
                &SystemRunner,
                &c,
            )
            .map_err(|e| format!("{dialect:?}: {e:?}"))?;
            let md = std::fs::read_to_string(&t)?;
            // `--ascii` escapes text (Pandoc keeps identifiers as they are).
            let title_line = md.lines().find(|l| l.contains("Title")).unwrap_or_default();
            assert!(
                title_line.is_ascii(),
                "{dialect:?}: ascii only
{md}"
            );
        }
        let back = import(
            &p,
            &dir.path().join("out.docx"),
            None,
            &SystemRunner,
            &c,
            PANDOC_TIMEOUT,
        )?;
        assert!(back.markdown.contains("Title 墨"), "{}", back.markdown);
        assert!(back.markdown.contains("| a"), "{}", back.markdown);
        Ok(())
    }
}
