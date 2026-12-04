//! In-process primary/secondary round trip over the real local socket
//! (Windows named pipe, Unix-domain socket on macOS and Linux), using a
//! unique per-test name so parallel runs never collide.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use pretty_assertions::assert_eq;
use sumi_host::{
    FORWARD_TIMEOUT, InstanceName, LaunchRequest, NEW_WINDOW_ARG, SingleInstanceError, Startup,
    acquire, parse_launch_args,
};

/// Removes the test's lock file when the test ends.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn unique_name(tag: &str) -> Result<(InstanceName, Cleanup), SingleInstanceError> {
    let name = InstanceName::new(&format!("sumiit-{tag}-{}", std::process::id()))?;
    let cleanup = Cleanup(name.lock_path().to_path_buf());
    Ok((name, cleanup))
}

#[test]
fn second_launch_forwards_resolved_arguments_to_primary() -> Result<(), SingleInstanceError> {
    let (name, _cleanup) = unique_name("roundtrip")?;
    let launch_cwd = tempfile::tempdir()?;

    // First launch: no arguments, becomes primary.
    let first = parse_launch_args(Vec::<String>::new(), launch_cwd.path());
    let Startup::Primary(primary) = acquire(&name, &first.request, FORWARD_TIMEOUT)? else {
        panic!("first launch must become primary");
    };
    let (server, requests) = primary.serve_channel()?;

    // Second launch from another directory with relative and absolute paths.
    let absolute = std::env::temp_dir().join("绝对 path.md");
    let second = parse_launch_args(
        [
            "notes/a.md".into(),
            "folder".into(),
            absolute.clone().into_os_string(),
        ],
        launch_cwd.path(),
    );
    assert!(matches!(
        acquire(&name, &second.request, FORWARD_TIMEOUT)?,
        Startup::Forwarded
    ));
    let received = requests
        .recv_timeout(FORWARD_TIMEOUT)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    assert_eq!(
        received,
        LaunchRequest {
            paths: vec![
                launch_cwd.path().join("notes").join("a.md"),
                launch_cwd.path().join("folder"),
                absolute,
            ],
            new_window: false,
        }
    );

    // Jump-list "New": internal argument only.
    let third = parse_launch_args([NEW_WINDOW_ARG], launch_cwd.path());
    assert!(matches!(
        acquire(&name, &third.request, FORWARD_TIMEOUT)?,
        Startup::Forwarded
    ));
    let received = requests
        .recv_timeout(FORWARD_TIMEOUT)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    assert_eq!(
        received,
        LaunchRequest {
            paths: Vec::new(),
            new_window: true,
        }
    );

    // After the primary shuts down, the next launch becomes primary.
    drop(server);
    assert!(matches!(
        requests.recv_timeout(Duration::from_millis(10)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    let Startup::Primary(next) = acquire(&name, &first.request, FORWARD_TIMEOUT)? else {
        panic!("name must be released after shutdown");
    };
    drop(next);
    Ok(())
}

#[test]
fn concurrent_secondaries_are_all_delivered() -> Result<(), SingleInstanceError> {
    let (name, _cleanup) = unique_name("concurrent")?;
    let Startup::Primary(primary) = acquire(&name, &LaunchRequest::default(), FORWARD_TIMEOUT)?
    else {
        panic!("first launch must become primary");
    };
    let (server, requests) = primary.serve_channel()?;
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let name = name.clone();
            std::thread::spawn(move || {
                let request = LaunchRequest {
                    paths: vec![std::env::temp_dir().join(format!("{i}.md"))],
                    new_window: false,
                };
                acquire(&name, &request, FORWARD_TIMEOUT).map(|s| matches!(s, Startup::Forwarded))
            })
        })
        .collect();
    for h in handles {
        assert!(matches!(h.join(), Ok(Ok(true))));
    }
    let mut got: Vec<PathBuf> = (0..8)
        .filter_map(|_| requests.recv_timeout(FORWARD_TIMEOUT).ok())
        .flat_map(|r| r.paths)
        .collect();
    got.sort();
    let mut want: Vec<PathBuf> = (0..8)
        .map(|i| std::env::temp_dir().join(format!("{i}.md")))
        .collect();
    want.sort();
    assert_eq!(got, want);
    drop(server);
    Ok(())
}
