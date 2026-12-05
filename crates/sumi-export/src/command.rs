//! Custom export commands and after-export commands
//! (`docs/design/export.md#formats-export-profiles`, `#export-write-safety`,
//! `docs/design/rendering.md#security-boundary-external-commands`,
//! `docs/design/quality.md#external-processes`).
//!
//! Commands come only from the user's Preferences: profiles carry them, the
//! YAML front-matter override can never set them. They run as shell command
//! lines (UTF-8 code page on Windows) after `${…}` variables are substituted.
//!
//! Variables:
//!
//! | Variable | Value |
//! |---|---|
//! | `${outputPath}` | Output path (for a file-target custom export: a staging file next to the target that replaces it only after success) |
//! | `${outputFolder}` | Folder of the output (the target folder itself for folder targets) |
//! | `${outputFileName}` | File name of the final target |
//! | `${currentPath}` | Path of the document on disk (empty for untitled documents) |
//! | `${currentFolder}` | Folder of the document |
//! | `${currentFileName}` | File name of the document |
//! | `${snapshotPath}` | A temporary UTF-8 file holding the frozen snapshot text, so unsaved edits are exported |
//!
//! Security rules: values are substituted verbatim inside the user's own
//! quoting, so a value containing a character that could end the quoting or
//! trigger shell expansion (`"` `` ` `` `$` `\` and line breaks on Unix,
//! `"` `%` `!` and line breaks on Windows) is refused and the command is not
//! run. Unknown `${name}` sequences are left unchanged.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sumi_host::process::{ProcessError, ProcessOutput, ProcessRequest, Program};

use crate::cancel::CancelToken;
use crate::error::ExportError;
use crate::pandoc::{ConversionOutput, ProcessRunner};
use crate::profile::{CustomOptions, SaveDialog};
use crate::snapshot::ExportSnapshot;
use crate::write::Staging;

/// Default limit for a custom or after-export command.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(300);

/// Variable values for one command run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandVars {
    /// `${outputPath}`.
    pub output_path: Option<PathBuf>,
    /// `${outputFolder}`.
    pub output_folder: Option<PathBuf>,
    /// `${outputFileName}`.
    pub output_file_name: Option<String>,
    /// `${currentPath}`.
    pub current_path: Option<PathBuf>,
    /// `${snapshotPath}`.
    pub snapshot_path: Option<PathBuf>,
}

impl CommandVars {
    /// Variables for the after-export command of an export to `target`.
    #[must_use]
    pub fn for_output(target: &Path, source: Option<&Path>) -> Self {
        Self {
            output_path: Some(target.to_path_buf()),
            output_folder: target.parent().map(Path::to_path_buf),
            output_file_name: target.file_name().map(|n| n.to_string_lossy().into_owned()),
            current_path: source.map(Path::to_path_buf),
            snapshot_path: None,
        }
    }

    fn value(&self, name: &str) -> Option<String> {
        let s = |p: &Option<PathBuf>| p.as_ref().map(|p| p.display().to_string());
        let cur = self.current_path.as_deref();
        match name {
            "outputPath" => s(&self.output_path),
            "outputFolder" => s(&self.output_folder),
            "outputFileName" => self.output_file_name.clone(),
            "currentPath" => Some(s(&self.current_path).unwrap_or_default()),
            "currentFolder" => Some(
                cur.and_then(Path::parent)
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            "currentFileName" => Some(
                cur.and_then(Path::file_name)
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
            "snapshotPath" => s(&self.snapshot_path),
            _ => None,
        }
    }
}

fn unsafe_char(c: char) -> bool {
    if cfg!(windows) {
        matches!(c, '"' | '%' | '!' | '\n' | '\r')
    } else {
        matches!(c, '"' | '`' | '$' | '\\' | '\n' | '\r')
    }
}

/// Substitutes `${name}` variables in a command template.
///
/// # Errors
///
/// [`ExportError::UnsafeVariable`] when a used value contains a character
/// that could break out of the command's quoting; [`ExportError::EmptyCommand`].
pub fn substitute(template: &str, vars: &CommandVars) -> Result<String, ExportError> {
    if template.trim().is_empty() {
        return Err(ExportError::EmptyCommand);
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find('}') {
            Some(j) => {
                let name = &after[..j];
                match vars.value(name) {
                    Some(v) => {
                        if v.chars().any(unsafe_char) {
                            return Err(ExportError::UnsafeVariable {
                                variable: name.to_owned(),
                            });
                        }
                        out.push_str(&v);
                    }
                    None => {
                        out.push_str("${");
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// Output of a shell command that exited successfully.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// The command line that ran (after substitution).
    pub command: String,
    /// Standard output.
    pub stdout: String,
    /// Error output.
    pub stderr: String,
}

fn run_shell(
    line: String,
    cwd: Option<&Path>,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
    timeout: Duration,
) -> Result<(String, ProcessOutput), ExportError> {
    cancel.check()?;
    let mut req = ProcessRequest::new(Program::Shell(line.clone()), timeout);
    req.cwd = cwd.map(Path::to_path_buf);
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
    Ok((line, out))
}

/// Runs a profile's after-export command for a successful export to
/// `target` (X07). The output is returned for "show command output".
///
/// # Errors
///
/// [`ExportError::CommandFailed`] with the error output, substitution,
/// process and cancellation errors. The exported file is not affected.
pub fn run_after_export(
    command: &str,
    target: &Path,
    source: Option<&Path>,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
) -> Result<CommandOutput, ExportError> {
    let line = substitute(command, &CommandVars::for_output(target, source))?;
    let cwd = target.parent();
    let (command, out) = run_shell(line, cwd, runner, cancel, COMMAND_TIMEOUT)?;
    Ok(CommandOutput {
        command,
        stdout: out.stdout_text(),
        stderr: out.stderr_text(),
    })
}

/// Runs a custom export command (X07).
///
/// `target` is the chosen file or folder (`None` for "no dialog"). For a
/// file target, `${outputPath}` is a staging file next to the target; it
/// replaces the target only after a successful exit and a non-empty output,
/// so a failure never damages an existing target (X09).
///
/// # Errors
///
/// [`ExportError::CommandFailed`] with the error output for a non-zero
/// exit, [`ExportError::NoOutput`], substitution, write, process and
/// cancellation errors.
pub fn run_custom_export(
    options: &CustomOptions,
    snapshot: &ExportSnapshot,
    target: Option<&Path>,
    runner: &dyn ProcessRunner,
    cancel: &CancelToken,
) -> Result<ConversionOutput, ExportError> {
    cancel.check()?;
    // Frozen text for `${snapshotPath}`: unsaved edits are exported too.
    let snap_file = tempfile::Builder::new()
        .prefix("sumi-snapshot-")
        .suffix(".md")
        .tempfile()
        .map_err(|e| ExportError::Write {
            path: std::env::temp_dir(),
            source: e,
        })?;
    std::fs::write(snap_file.path(), snapshot.text()).map_err(|e| ExportError::Write {
        path: snap_file.path().to_path_buf(),
        source: e,
    })?;
    let mut vars = CommandVars {
        current_path: snapshot.path().map(Path::to_path_buf),
        snapshot_path: Some(snap_file.path().to_path_buf()),
        ..CommandVars::default()
    };
    let cwd = snapshot.base_dir().map(Path::to_path_buf);
    match (options.dialog, target) {
        (SaveDialog::File, Some(target)) => {
            let target = std::path::absolute(target).unwrap_or_else(|_| target.to_path_buf());
            let staging = Staging::new(&target)?;
            vars.output_path = Some(staging.path().to_path_buf());
            vars.output_folder = target.parent().map(Path::to_path_buf);
            vars.output_file_name = target.file_name().map(|n| n.to_string_lossy().into_owned());
            let line = substitute(&options.command, &vars)?;
            let (_, out) = run_shell(line, cwd.as_deref(), runner, cancel, COMMAND_TIMEOUT)?;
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
        (SaveDialog::File, None) => Err(ExportError::InvalidProfile("target".into())),
        (SaveDialog::Folder, target) => {
            let folder = target.ok_or_else(|| ExportError::InvalidProfile("target".into()))?;
            vars.output_path = Some(folder.to_path_buf());
            vars.output_folder = Some(folder.to_path_buf());
            vars.output_file_name = folder.file_name().map(|n| n.to_string_lossy().into_owned());
            let line = substitute(&options.command, &vars)?;
            let (_, out) = run_shell(line, cwd.as_deref(), runner, cancel, COMMAND_TIMEOUT)?;
            Ok(ConversionOutput {
                target: folder.to_path_buf(),
                stdout: out.stdout_text(),
                stderr: out.stderr_text(),
            })
        }
        (SaveDialog::None, _) => {
            let line = substitute(&options.command, &vars)?;
            let (_, out) = run_shell(line, cwd.as_deref(), runner, cancel, COMMAND_TIMEOUT)?;
            Ok(ConversionOutput {
                target: PathBuf::new(),
                stdout: out.stdout_text(),
                stderr: out.stderr_text(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pandoc::SystemRunner;
    use crate::pandoc::tests::{Fake, ok};
    use pretty_assertions::assert_eq;
    use std::cell::RefCell;

    #[test]
    fn x07_substitutes_variables() -> Result<(), ExportError> {
        let vars =
            CommandVars::for_output(Path::new("/out/My Doc.pdf"), Some(Path::new("/notes/a.md")));
        let p = |s: &str| PathBuf::from(s).display().to_string();
        assert_eq!(
            substitute(
                "git add \"${outputPath}\" && echo ${outputFileName} ${unknown} ${currentFileName}",
                &vars
            )?,
            format!(
                "git add \"{}\" && echo My Doc.pdf ${{unknown}} a.md",
                p("/out/My Doc.pdf")
            )
        );
        assert_eq!(
            substitute("cp ${currentPath} x", &vars)?,
            format!("cp {} x", p("/notes/a.md"))
        );
        assert_eq!(substitute("a ${", &vars)?, "a ${");
        assert!(matches!(
            substitute("  ", &vars),
            Err(ExportError::EmptyCommand)
        ));
        Ok(())
    }

    #[test]
    fn refuses_values_that_escape_quoting() {
        let evil = if cfg!(windows) {
            "/out/a%PATH%.pdf"
        } else {
            "/out/a\"; rm -rf ~; \".pdf"
        };
        let vars = CommandVars::for_output(Path::new(evil), None);
        assert!(matches!(
            substitute("git add \"${outputPath}\"", &vars),
            Err(ExportError::UnsafeVariable { variable }) if variable == "outputPath"
        ));
        // Unused unsafe values do not matter.
        assert!(substitute("echo ok", &vars).is_ok());
    }

    #[test]
    fn x07_after_export_output_is_returned() -> Result<(), ExportError> {
        let fake = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| Ok(ok("added\n"))),
        };
        let out = run_after_export(
            "git add \"${outputPath}\"",
            Path::new("/out/a.pdf"),
            None,
            &fake,
            &CancelToken::new(),
        )?;
        assert_eq!(out.stdout, "added\n");
        let req = &fake.requests.borrow()[0];
        assert!(matches!(&req.program, Program::Shell(s) if s.contains("a.pdf")));
        let failing = Fake {
            requests: RefCell::new(vec![]),
            respond: Box::new(|_| {
                Ok(ProcessOutput {
                    code: Some(1),
                    success: false,
                    stdout: vec![],
                    stderr: b"fatal: not a git repository".to_vec(),
                    truncated: false,
                })
            }),
        };
        assert!(matches!(
            run_after_export("git add x", Path::new("/o/a.pdf"), None, &failing, &CancelToken::new()),
            Err(ExportError::CommandFailed { stderr, .. }) if stderr.contains("fatal")
        ));
        Ok(())
    }

    #[test]
    fn x07_x09_custom_export_with_real_shell() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join("out.txt");
        std::fs::write(&target, b"OLD")?;
        let snap =
            ExportSnapshot::parse("# Unsaved 墨\n", None, sumi_syntax::ParseOptions::default());
        let copy = if cfg!(windows) {
            "copy /Y \"${snapshotPath}\" \"${outputPath}\" >nul"
        } else {
            "cp \"${snapshotPath}\" \"${outputPath}\""
        };
        let ok_opts = CustomOptions {
            command: copy.into(),
            dialog: SaveDialog::File,
            extension: "txt".into(),
        };
        let out = run_custom_export(
            &ok_opts,
            &snap,
            Some(&target),
            &SystemRunner,
            &CancelToken::new(),
        )?;
        assert_eq!(out.target, std::path::absolute(&target)?);
        assert_eq!(std::fs::read_to_string(&target)?, "# Unsaved 墨\n");
        // A failing command never damages the existing target.
        std::fs::write(&target, b"OLD")?;
        let fail = CustomOptions {
            command: if cfg!(windows) {
                "echo partial> \"${outputPath}\" & exit 2".into()
            } else {
                "echo partial > \"${outputPath}\"; echo boom >&2; exit 2".into()
            },
            dialog: SaveDialog::File,
            extension: "txt".into(),
        };
        let r = run_custom_export(
            &fail,
            &snap,
            Some(&target),
            &SystemRunner,
            &CancelToken::new(),
        );
        assert!(
            matches!(r, Err(ExportError::CommandFailed { code: Some(2), .. })),
            "{r:?}"
        );
        assert_eq!(std::fs::read(&target)?, b"OLD");
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1, "staging removed");
        Ok(())
    }
}
