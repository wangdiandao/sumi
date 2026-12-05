//! Running external processes (`docs/design/quality.md#external-processes`,
//! `docs/architecture.md#process-and-threading`).
//!
//! Pandoc is invoked with an argument vector ([`Program::Exec`]); upload
//! commands, post-export commands and custom export commands are shell
//! command lines ([`Program::Shell`]). On Windows the console code page is
//! switched to UTF-8 (65001) before a shell command line runs (in a nested
//! `cmd`, see [`shell_command`]), and no console window is shown.
//!
//! [`run`] is synchronous: callers run it on a background thread and pass a
//! cancellation check. A timeout or a cancellation kills the child. The exit
//! status is always reported: a process that exits does not by itself mean
//! success, callers MUST check [`ProcessOutput::success`] and show
//! [`ProcessOutput::stderr`].

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Default cap for captured stdout / stderr (2 MiB, the upload command output
/// buffer of `docs/design/quality.md#resource-budgets`).
pub const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;

/// Poll interval while waiting for the child.
const POLL: Duration = Duration::from_millis(15);

/// What to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Program {
    /// A program with an argument vector; no shell is involved.
    Exec {
        /// Executable path or name (looked up on `PATH` by the OS).
        program: PathBuf,
        /// Arguments, passed verbatim.
        args: Vec<OsString>,
    },
    /// A shell command line (`cmd.exe` on Windows, `/bin/sh` elsewhere).
    Shell(String),
}

/// A process to run.
#[derive(Debug, Clone)]
pub struct ProcessRequest {
    /// Program.
    pub program: Program,
    /// Working directory.
    pub cwd: Option<PathBuf>,
    /// Bytes written to stdin (stdin is closed afterwards); `None` = no stdin.
    pub stdin: Option<Vec<u8>>,
    /// Extra environment variables.
    pub env: Vec<(OsString, OsString)>,
    /// Wall-clock limit; the child is killed when it is exceeded.
    pub timeout: Duration,
    /// Cap for each of stdout / stderr; the rest is discarded.
    pub output_limit: usize,
}

impl ProcessRequest {
    /// A request with no stdin, no extra environment, the given timeout and
    /// the default [`OUTPUT_LIMIT`].
    #[must_use]
    pub fn new(program: Program, timeout: Duration) -> Self {
        Self {
            program,
            cwd: None,
            stdin: None,
            env: Vec::new(),
            timeout,
            output_limit: OUTPUT_LIMIT,
        }
    }
}

/// Result of a process that ran to completion (it exited by itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Exit code (`None` when terminated by a signal).
    pub code: Option<i32>,
    /// Whether the exit status reports success (code 0).
    pub success: bool,
    /// Captured stdout (up to the limit).
    pub stdout: Vec<u8>,
    /// Captured stderr (up to the limit).
    pub stderr: Vec<u8>,
    /// Whether stdout or stderr exceeded the limit.
    pub truncated: bool,
}

impl ProcessOutput {
    /// Stdout decoded as UTF-8 (lossy).
    #[must_use]
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// Stderr decoded as UTF-8 (lossy).
    #[must_use]
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// Why a process did not run to completion.
#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    /// The program could not be found.
    #[error("program not found: {0}")]
    NotFound(PathBuf),
    /// The process could not be started or waited on.
    #[error("process I/O error: {0}")]
    Io(#[from] io::Error),
    /// The timeout elapsed; the child was killed.
    #[error("process timed out")]
    TimedOut {
        /// Output captured before the kill.
        stderr: Vec<u8>,
    },
    /// Cancelled by the caller; the child was killed.
    #[error("process cancelled")]
    Cancelled,
}

impl ProcessError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound(_) => "process_not_found",
            Self::Io(_) => "process_io",
            Self::TimedOut { .. } => "process_timeout",
            Self::Cancelled => "process_cancelled",
        }
    }
}

fn reader<R: Read + Send + 'static>(mut src: R, limit: usize) -> JoinHandle<(Vec<u8>, bool)> {
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut truncated = false;
        let mut buf = [0u8; 8192];
        loop {
            match src.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = limit.saturating_sub(out.len());
                    if n > room {
                        truncated = true;
                    }
                    out.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        (out, truncated)
    })
}

fn build_command(program: &Program) -> Command {
    match program {
        Program::Exec { program, args } => {
            let mut c = Command::new(program);
            c.args(args);
            c
        }
        Program::Shell(line) => shell_command(line),
    }
}

/// The platform shell command for a command line.
///
/// Windows: `cmd.exe /D /S /C "chcp 65001>nul & cmd.exe /D /S /C "<line>""`
/// (passed as a raw command line so `cmd` sees the user's quoting
/// unchanged). The line runs in a nested `cmd` because `cmd` keeps the code
/// page it parsed the line with: a command on the same line as `chcp` would
/// still write in the legacy code page. Elsewhere `/bin/sh -c <line>`.
#[must_use]
pub fn shell_command(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd.exe");
        c.raw_arg(format!(
            "/D /S /C \"chcp 65001>nul & cmd.exe /D /S /C \"{line}\"\""
        ));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(line);
        c
    }
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Runs a process to completion, a timeout or a cancellation.
///
/// `is_cancelled` is polled while the child runs.
///
/// # Errors
///
/// [`ProcessError`] when the process cannot start, times out or is cancelled.
/// A non-zero exit is NOT an error here; check [`ProcessOutput::success`].
pub fn run(
    request: &ProcessRequest,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<ProcessOutput, ProcessError> {
    if is_cancelled() {
        return Err(ProcessError::Cancelled);
    }
    let mut cmd = build_command(&request.program);
    if let Some(dir) = &request.cwd {
        cmd.current_dir(dir);
    }
    for (k, v) in &request.env {
        cmd.env(k, v);
    }
    cmd.stdin(if request.stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let name = match &request.program {
                Program::Exec { program, .. } => program.clone(),
                Program::Shell(_) => PathBuf::from("shell"),
            };
            return Err(ProcessError::NotFound(name));
        }
        Err(e) => return Err(e.into()),
    };
    let writer = match (child.stdin.take(), &request.stdin) {
        (Some(mut sink), Some(bytes)) => {
            let bytes = bytes.clone();
            Some(thread::spawn(move || {
                // A child that exits early closes the pipe; that is not our error.
                let _ = sink.write_all(&bytes);
            }))
        }
        _ => None,
    };
    let out = child.stdout.take().map(|s| reader(s, request.output_limit));
    let err = child.stderr.take().map(|s| reader(s, request.output_limit));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if is_cancelled() {
            kill(&mut child);
            return Err(ProcessError::Cancelled);
        }
        if start.elapsed() >= request.timeout {
            kill(&mut child);
            let stderr = err
                .and_then(|h| h.join().ok())
                .map(|(b, _)| b)
                .unwrap_or_default();
            return Err(ProcessError::TimedOut { stderr });
        }
        thread::sleep(POLL);
    };
    if let Some(w) = writer {
        let _ = w.join();
    }
    let (stdout, t1) = out.and_then(|h| h.join().ok()).unwrap_or_default();
    let (stderr, t2) = err.and_then(|h| h.join().ok()).unwrap_or_default();
    Ok(ProcessOutput {
        code: status.code(),
        success: status.success(),
        stdout,
        stderr,
        truncated: t1 || t2,
    })
}

/// Looks an executable up on `PATH` (with `PATHEXT` on Windows).
#[must_use]
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    find_in(name, &std::env::split_paths(&path).collect::<Vec<_>>())
}

/// Looks an executable up in the given directories.
#[must_use]
pub fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let candidates: Vec<String> = if cfg!(windows) && Path::new(name).extension().is_none() {
        let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        exts.split(';')
            .filter(|e| !e.is_empty())
            .map(|e| format!("{name}{}", e.to_ascii_lowercase()))
            .collect()
    } else {
        vec![name.to_owned()]
    };
    dirs.iter()
        .flat_map(|d| candidates.iter().map(move |c| d.join(c)))
        .find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo(text: &str) -> Program {
        Program::Shell(format!("echo {text}"))
    }

    #[test]
    fn captures_output_and_status() -> Result<(), ProcessError> {
        let out = run(
            &ProcessRequest::new(echo("hello"), Duration::from_secs(30)),
            &|| false,
        )?;
        assert!(out.success);
        assert_eq!(out.code, Some(0));
        assert!(out.stdout_text().contains("hello"));
        Ok(())
    }

    #[test]
    fn nonzero_exit_is_reported_not_success() -> Result<(), ProcessError> {
        let out = run(
            &ProcessRequest::new(Program::Shell("exit 3".into()), Duration::from_secs(30)),
            &|| false,
        )?;
        assert!(!out.success);
        assert_eq!(out.code, Some(3));
        Ok(())
    }

    #[test]
    fn shell_output_is_utf8() -> Result<(), ProcessError> {
        let out = run(
            &ProcessRequest::new(echo("墨"), Duration::from_secs(30)),
            &|| false,
        )?;
        assert!(out.stdout_text().contains('墨'), "{:?}", out.stdout_text());
        Ok(())
    }

    #[test]
    fn feeds_stdin() -> Result<(), ProcessError> {
        let filter = if cfg!(windows) { "sort" } else { "cat" };
        let mut req = ProcessRequest::new(Program::Shell(filter.into()), Duration::from_secs(30));
        req.stdin = Some(
            b"piped-input
"
            .to_vec(),
        );
        let out = run(&req, &|| false)?;
        assert!(out.success);
        assert!(
            out.stdout_text().contains("piped-input"),
            "{:?}",
            out.stdout_text()
        );
        Ok(())
    }

    #[test]
    fn cancelled_before_start() {
        let r = run(
            &ProcessRequest::new(echo("x"), Duration::from_secs(30)),
            &|| true,
        );
        assert!(matches!(r, Err(ProcessError::Cancelled)));
    }

    #[test]
    fn zero_timeout_kills() {
        let slow = if cfg!(windows) {
            "ping -n 30 127.0.0.1 >nul"
        } else {
            "sleep 30"
        };
        let r = run(
            &ProcessRequest::new(Program::Shell(slow.into()), Duration::ZERO),
            &|| false,
        );
        assert!(matches!(r, Err(ProcessError::TimedOut { .. })), "{r:?}");
    }

    #[test]
    fn missing_program() {
        let r = run(
            &ProcessRequest::new(
                Program::Exec {
                    program: "sumi-definitely-missing-program".into(),
                    args: vec![],
                },
                Duration::from_secs(5),
            ),
            &|| false,
        );
        assert!(matches!(r, Err(ProcessError::NotFound(_))), "{r:?}");
    }

    #[test]
    fn output_is_capped() -> Result<(), ProcessError> {
        let mut req = ProcessRequest::new(echo("0123456789"), Duration::from_secs(30));
        req.output_limit = 4;
        let out = run(&req, &|| false)?;
        assert_eq!(out.stdout.len(), 4);
        assert!(out.truncated);
        Ok(())
    }

    #[test]
    fn find_in_dirs() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::write(dir.path().join(name), b"")?;
        let found = find_in("tool", &[dir.path().to_path_buf()]);
        assert_eq!(found, Some(dir.path().join(name)));
        assert_eq!(find_in("nope", &[dir.path().to_path_buf()]), None);
        Ok(())
    }
}
