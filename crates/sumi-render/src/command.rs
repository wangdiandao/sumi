//! Security boundary for external commands
//! (`docs/design/rendering.md#security-boundary-external-commands`,
//! `#image-upload`).
//!
//! Upload commands, commands run after export and custom export commands
//! come only from what the user typed in Preferences. Document content and
//! front matter can neither create nor modify them, and opening or
//! previewing a document never runs one. These rules are encoded as types
//! and pure checks; the process itself is started by the application.

use std::path::Path;

/// Where a command string was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandOrigin {
    /// Entered by the user in Preferences (including the advanced
    /// configuration file the user edits).
    Preferences,
    /// A YAML front-matter field.
    FrontMatter,
    /// Any other document content (body text, HTML, links).
    DocumentContent,
}

/// What asks for the command to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandTrigger {
    /// An explicit user action (a menu command, inserting an image under the
    /// upload rule, starting an export).
    UserAction,
    /// Opening a document.
    DocumentOpen,
    /// Rendering or previewing a document.
    Preview,
}

/// Why a command was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandRejected {
    /// The command did not come from Preferences.
    #[error("external commands can only be configured in Preferences")]
    NotFromPreferences,
    /// No user action asked for it.
    #[error("external commands only run on an explicit user action")]
    NotUserInitiated,
    /// Nothing configured.
    #[error("no command is configured")]
    Empty,
    /// An argument cannot be passed safely through the shell.
    #[error("the path cannot be passed safely to the shell: {0}")]
    UnsafeArgument(String),
}

impl CommandRejected {
    /// Stable error code, also the localization message key suffix.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFromPreferences => "command.not-from-preferences",
            Self::NotUserInitiated => "command.not-user-initiated",
            Self::Empty => "command.empty",
            Self::UnsafeArgument(_) => "command.unsafe-argument",
        }
    }
}

/// A command the user configured in Preferences. The only way to obtain one
/// is [`UserCommand::new`] with [`CommandOrigin::Preferences`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCommand {
    text: String,
}

impl UserCommand {
    /// Accepts `text` only when it comes from Preferences.
    ///
    /// # Errors
    /// [`CommandRejected::NotFromPreferences`] for any other origin,
    /// [`CommandRejected::Empty`] for a blank command.
    pub fn new(text: &str, origin: CommandOrigin) -> Result<Self, CommandRejected> {
        if origin != CommandOrigin::Preferences {
            return Err(CommandRejected::NotFromPreferences);
        }
        let text = text.trim();
        if text.is_empty() {
            return Err(CommandRejected::Empty);
        }
        Ok(Self {
            text: text.to_owned(),
        })
    }

    /// The command text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

/// Checks that a run is user-initiated.
///
/// # Errors
/// [`CommandRejected::NotUserInitiated`] for document open and preview.
pub fn authorize_run(trigger: CommandTrigger) -> Result<(), CommandRejected> {
    match trigger {
        CommandTrigger::UserAction => Ok(()),
        CommandTrigger::DocumentOpen | CommandTrigger::Preview => {
            Err(CommandRejected::NotUserInitiated)
        }
    }
}

/// The shell a command line is handed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    /// `sh -c` (macOS, Linux).
    Posix,
    /// PowerShell `-Command`.
    PowerShell,
    /// `cmd.exe /C`.
    Cmd,
}

/// Quotes one argument so the shell passes it through literally.
///
/// # Errors
/// [`CommandRejected::UnsafeArgument`] when the value cannot be quoted
/// safely for `shell` (NUL or line breaks anywhere; `"`, `%` or `!` for
/// `cmd.exe`, which expands variables even inside quotes).
pub fn quote_argument(shell: ShellKind, arg: &str) -> Result<String, CommandRejected> {
    let unsafe_arg = || Err(CommandRejected::UnsafeArgument(arg.to_owned()));
    if arg.contains(['\0', '\n', '\r']) {
        return unsafe_arg();
    }
    Ok(match shell {
        ShellKind::Posix => format!("'{}'", arg.replace('\'', "'\\''")),
        ShellKind::PowerShell => {
            let mut out = String::from("'");
            for c in arg.chars() {
                // PowerShell also treats typographic single quotes as quotes.
                if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                    out.push(c);
                }
                out.push(c);
            }
            out.push('\'');
            out
        }
        ShellKind::Cmd => {
            if arg.contains(['"', '%', '!']) {
                return unsafe_arg();
            }
            format!("\"{arg}\"")
        }
    })
}

/// `command + escaped list of image paths` for a custom / command-line
/// upload service.
///
/// # Errors
/// See [`quote_argument`].
pub fn upload_command_line(
    command: &UserCommand,
    shell: ShellKind,
    images: &[&Path],
) -> Result<String, CommandRejected> {
    let mut line = command.as_str().to_owned();
    for image in images {
        line.push(' ');
        line.push_str(&quote_argument(shell, &image.to_string_lossy())?);
    }
    Ok(line)
}

/// Extracts the uploaded URLs from the last lines of an upload command's
/// standard output: the last `count` lines that start with `http://`,
/// `https://`, `ftp://` or `file://`, in order. `None` when fewer were
/// printed, in which case every local reference is kept.
#[must_use]
pub fn extract_uploaded_urls(stdout: &str, count: usize) -> Option<Vec<String>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let mut urls: Vec<String> = stdout
        .lines()
        .rev()
        .map(str::trim)
        .filter(|l| {
            let lower = l.get(..8).unwrap_or(l).to_ascii_lowercase();
            ["http://", "https://", "ftp://", "file://"]
                .iter()
                .any(|p| lower.starts_with(p))
        })
        .take(count)
        .map(str::to_owned)
        .collect();
    if urls.len() < count {
        return None;
    }
    urls.reverse();
    Some(urls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_preferences_define_commands() {
        assert!(UserCommand::new("picgo upload", CommandOrigin::Preferences).is_ok());
        for origin in [CommandOrigin::FrontMatter, CommandOrigin::DocumentContent] {
            assert_eq!(
                UserCommand::new("rm -rf /", origin),
                Err(CommandRejected::NotFromPreferences)
            );
        }
        assert_eq!(
            UserCommand::new("  ", CommandOrigin::Preferences),
            Err(CommandRejected::Empty)
        );
    }

    #[test]
    fn opening_or_previewing_never_runs() {
        assert!(authorize_run(CommandTrigger::UserAction).is_ok());
        assert_eq!(
            authorize_run(CommandTrigger::DocumentOpen),
            Err(CommandRejected::NotUserInitiated)
        );
        assert_eq!(
            authorize_run(CommandTrigger::Preview),
            Err(CommandRejected::NotUserInitiated)
        );
    }

    #[test]
    fn u10_paths_cannot_inject_commands() {
        let p = "/tmp/a'; rm -rf ~; echo '.png";
        assert_eq!(
            quote_argument(ShellKind::Posix, p).ok().as_deref(),
            Some("'/tmp/a'\\''; rm -rf ~; echo '\\''.png'")
        );
        assert_eq!(
            quote_argument(ShellKind::PowerShell, "C:\\a'b’c.png")
                .ok()
                .as_deref(),
            Some("'C:\\a''b’’c.png'")
        );
        assert_eq!(
            quote_argument(ShellKind::Cmd, "C:\\a & b.png")
                .ok()
                .as_deref(),
            Some("\"C:\\a & b.png\"")
        );
        for bad in ["C:\\%PATH%.png", "a\"b", "a!b"] {
            assert!(quote_argument(ShellKind::Cmd, bad).is_err(), "{bad}");
        }
        assert!(quote_argument(ShellKind::Posix, "a\nb").is_err());
        let cmd = UserCommand::new("upload-tool", CommandOrigin::Preferences)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            upload_command_line(
                &cmd,
                ShellKind::Posix,
                &[Path::new("/x/a b.png"), Path::new("/y.png")]
            )
            .ok()
            .as_deref(),
            Some("upload-tool '/x/a b.png' '/y.png'")
        );
    }

    #[test]
    fn uploaded_urls_come_from_the_last_lines() {
        let out = "PicGo SUCCESS:\nhttps://old.example/x.png\n[INFO] done\n  https://cdn.example/a.png\nHTTPS://cdn.example/b.png\n";
        assert_eq!(
            extract_uploaded_urls(out, 2),
            Some(vec![
                "https://cdn.example/a.png".to_owned(),
                "HTTPS://cdn.example/b.png".to_owned()
            ])
        );
        assert_eq!(extract_uploaded_urls("error: auth failed", 1), None);
        assert_eq!(extract_uploaded_urls(out, 4), None);
    }
}
