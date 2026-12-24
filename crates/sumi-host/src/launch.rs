//! Launch-argument parsing.
//!
//! Specification: `docs/design/product.md#launch-arguments-file-associations`
//! and `docs/design/product.md#startup-restoration`.
//!
//! - The command line accepts zero or more file or folder paths.
//! - There are no user-level switches (no `--readonly`, no `--safe-mode`).
//! - The Windows taskbar jump list "New" opens a new window with an internal
//!   argument, [`NEW_WINDOW_ARG`].
//!
//! Relative paths are resolved against the working directory of the launching
//! process before the request is used or forwarded, because the running
//! instance has a different working directory. Paths are not checked for
//! existence or kind here: whether a path is a file or a folder, and the
//! "open failure" for a missing file, are decided by the open command when
//! the request is handled (the file system can change between launch and
//! handling, and a missing file MUST NOT be created).

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// Internal argument used by the Windows jump list "New" entry.
///
/// It is not a user-level switch and is not documented as one.
pub const NEW_WINDOW_ARG: &str = "--new-window";

/// End-of-options marker: every later argument is a path, even if it starts
/// with `-`.
const END_OF_OPTIONS: &str = "--";

/// A normalized launch request, either from this process's own command line
/// or forwarded by a second launch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    /// Absolute file or folder paths, in command-line order.
    pub paths: Vec<PathBuf>,
    /// The internal "new window" argument was given.
    pub new_window: bool,
}

impl LaunchRequest {
    /// The request of a macOS open-files event: the local paths of its
    /// `file:` URLs, in order. Other URLs are skipped.
    #[must_use]
    pub fn from_file_urls<S: AsRef<str>>(urls: &[S]) -> Self {
        Self {
            paths: urls
                .iter()
                .filter_map(|u| file_url_path(u.as_ref()))
                .collect(),
            new_window: false,
        }
    }

    /// True when the request names no path and does not ask for a new window.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.new_window
    }
}

/// The path of a local `file:` URL.
fn file_url_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') {
        return None; // another host
    }
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = path.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

/// Result of [`parse_launch_args`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedLaunch {
    /// The normalized request.
    pub request: LaunchRequest,
    /// Arguments that were ignored: unknown option-like arguments (for
    /// example the `-psn_…` process serial number some macOS launchers add)
    /// and empty arguments. Kept for diagnostics only.
    pub ignored: Vec<OsString>,
}

/// Parses launch arguments (without the program name).
///
/// `cwd` is the working directory of the launching process; relative paths
/// are joined to it and lexically normalized (`.` components are dropped,
/// `..` is kept because resolving it lexically is wrong across symlinks).
///
/// Rules:
/// - [`NEW_WINDOW_ARG`] sets [`LaunchRequest::new_window`];
/// - `--` ends option recognition; every later argument is a path;
/// - any other argument starting with `-` before `--` is ignored (there are
///   no user-level switches); a path starting with `-` can be passed after
///   `--` or as `./-name`;
/// - empty arguments are ignored;
/// - everything else is a file or folder path.
pub fn parse_launch_args<I, S>(args: I, cwd: &Path) -> ParsedLaunch
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut parsed = ParsedLaunch::default();
    let mut options_ended = false;
    for arg in args {
        let arg: OsString = arg.into();
        if arg.is_empty() {
            parsed.ignored.push(arg);
            continue;
        }
        if !options_ended {
            if arg == END_OF_OPTIONS {
                options_ended = true;
                continue;
            }
            if arg == NEW_WINDOW_ARG {
                parsed.request.new_window = true;
                continue;
            }
            if starts_with_dash(&arg) {
                parsed.ignored.push(arg);
                continue;
            }
        }
        parsed.request.paths.push(resolve(Path::new(&arg), cwd));
    }
    parsed
}

fn starts_with_dash(arg: &OsStr) -> bool {
    arg.as_encoded_bytes().first() == Some(&b'-')
}

/// Joins `path` to `cwd` when relative and drops `.` components.
pub(crate) fn resolve(path: &Path, cwd: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    // Windows drive-relative paths (`C:foo`) stay relative after `join`;
    // let the OS resolve them against that drive's working directory.
    let joined = if joined.is_absolute() {
        joined
    } else {
        std::path::absolute(&joined).unwrap_or(joined)
    };
    normalize(&joined)
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[cfg(windows)]
    fn cwd() -> PathBuf {
        PathBuf::from(r"C:\work\notes")
    }
    #[cfg(not(windows))]
    fn cwd() -> PathBuf {
        PathBuf::from("/work/notes")
    }

    fn parse(args: &[&str]) -> ParsedLaunch {
        parse_launch_args(args.iter().copied(), &cwd())
    }

    #[test]
    fn file_urls_become_paths() {
        let urls = [
            "file:///Users/me/My%20Notes/%E7%AC%94%E8%AE%B0.md",
            "https://example.com/a.md",
            "file://localhost/tmp/b.md",
            "file://server/share/c.md",
            "file:///tmp/bad%2",
            "file:///tmp/%",
        ];
        assert_eq!(
            LaunchRequest::from_file_urls(&urls).paths,
            [
                PathBuf::from("/Users/me/My Notes/笔记.md"),
                PathBuf::from("/tmp/b.md")
            ]
        );
    }

    #[test]
    fn no_arguments_is_an_empty_request() {
        let p = parse(&[]);
        assert!(p.request.is_empty());
        assert!(p.ignored.is_empty());
    }

    #[test]
    fn relative_paths_resolve_against_launch_cwd_in_order() {
        let p = parse(&["a.md", "./sub/b.md", "folder", "../up.md"]);
        assert_eq!(
            p.request.paths,
            vec![
                cwd().join("a.md"),
                cwd().join("sub").join("b.md"),
                cwd().join("folder"),
                cwd().join("..").join("up.md"),
            ]
        );
        assert!(!p.request.new_window);
    }

    #[cfg(not(windows))]
    #[test]
    fn absolute_paths_are_kept() {
        let p = parse(&["/abs/x.md", "/abs/./dir/"]);
        assert_eq!(
            p.request.paths,
            vec![PathBuf::from("/abs/x.md"), PathBuf::from("/abs/dir")]
        );
    }

    #[cfg(windows)]
    #[test]
    fn absolute_and_root_relative_paths_on_windows() {
        let p = parse(&[r"D:\docs\x.md", r"\root.md", r"\\server\share\y.md"]);
        assert_eq!(
            p.request.paths,
            vec![
                PathBuf::from(r"D:\docs\x.md"),
                PathBuf::from(r"C:\root.md"),
                PathBuf::from(r"\\server\share\y.md"),
            ]
        );
    }

    #[test]
    fn new_window_internal_argument() {
        let p = parse(&[NEW_WINDOW_ARG]);
        assert!(p.request.new_window);
        assert!(p.request.paths.is_empty());
        assert!(!p.request.is_empty());
    }

    #[test]
    fn no_user_level_switches_unknown_options_are_ignored() {
        let p = parse(&["--readonly", "--safe-mode", "-psn_0_12345", "x.md"]);
        assert_eq!(p.request.paths, vec![cwd().join("x.md")]);
        assert_eq!(
            p.ignored,
            vec![
                OsString::from("--readonly"),
                OsString::from("--safe-mode"),
                OsString::from("-psn_0_12345"),
            ]
        );
    }

    #[test]
    fn end_of_options_makes_dash_arguments_paths() {
        let p = parse(&["--", "-dash.md", NEW_WINDOW_ARG, "--"]);
        assert_eq!(
            p.request.paths,
            vec![
                cwd().join("-dash.md"),
                cwd().join(NEW_WINDOW_ARG),
                cwd().join("--"),
            ]
        );
        assert!(!p.request.new_window);
    }

    #[test]
    fn empty_arguments_are_ignored() {
        let p = parse(&["", "a.md"]);
        assert_eq!(p.request.paths, vec![cwd().join("a.md")]);
        assert_eq!(p.ignored, vec![OsString::new()]);
    }

    #[test]
    fn duplicate_paths_are_kept_in_order() {
        let p = parse(&["a.md", "a.md"]);
        assert_eq!(
            p.request.paths,
            vec![cwd().join("a.md"), cwd().join("a.md")]
        );
    }

    #[test]
    fn non_ascii_paths() {
        let p = parse(&["笔记 草稿.md"]);
        assert_eq!(p.request.paths, vec![cwd().join("笔记 草稿.md")]);
    }
}
