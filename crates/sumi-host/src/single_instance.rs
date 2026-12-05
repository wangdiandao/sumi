//! Single instance and launch-argument forwarding.
//!
//! Specification: `docs/design/product.md#startup-restoration` and
//! `docs/design/product.md#launch-arguments-file-associations`; stack
//! adaptation A12 (`docs/architecture.md#a12`): a single-instance lock plus an
//! `interprocess` local socket / named pipe.
//!
//! # Protocol
//!
//! 1. Every launch opens the per-user lock file and tries to take its
//!    exclusive lock. The OS releases the lock when the holder exits, even
//!    after a crash, so a lock is never stale.
//! 2. The lock holder is the **primary**. It removes a socket file left
//!    behind by a crashed primary (Unix only; named pipes cannot be stale)
//!    and listens on the per-user local socket.
//! 3. Any other launch is a **secondary**: it connects, sends its
//!    already-resolved [`LaunchRequest`], waits for the one-byte
//!    acknowledgement and then exits successfully. While the lock is held
//!    but the socket is not reachable yet (the primary is still starting, or
//!    is busy), it retries every 50 ms.
//! 4. If no acknowledgement arrives within the timeout (default
//!    [`FORWARD_TIMEOUT`]), the primary is considered non-responsive and
//!    [`SingleInstanceError::Unresponsive`] is returned. If the lock becomes
//!    free during the wait (the primary exited), the secondary becomes the
//!    primary instead.
//!
//! The specification gives no forwarding timeout; [`FORWARD_TIMEOUT`] is the
//! documented default.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use interprocess::ConnectWaitMode;
use interprocess::local_socket::traits::{Listener as _, Stream as _};
use interprocess::local_socket::{ConnectOptions, Listener, ListenerOptions, Stream};

use crate::launch::LaunchRequest;
use crate::platform::{self, Endpoint, SocketName};
use crate::wire::{self, ReadError, Reply};

/// Default time a secondary launch waits for the primary to acknowledge a
/// forwarded request before reporting it as non-responsive.
pub const FORWARD_TIMEOUT: Duration = Duration::from_secs(5);

/// Delay between connection attempts while the primary is not reachable yet.
const RETRY_INTERVAL: Duration = Duration::from_millis(50);
/// How long binding retries while a previous primary's pipe is torn down.
const REBIND_TIMEOUT: Duration = Duration::from_millis(1000);

/// How long the primary waits for a connected client to send its request
/// (where the platform supports socket timeouts).
const SERVER_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum length of an application ID.
const MAX_APP_ID_LEN: usize = 40;

/// Identifies the single-instance scope: one primary per user and app ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceName {
    app_id: String,
    endpoint: Endpoint,
}

impl InstanceName {
    /// Builds the per-user name for `app_id` (`sumi` for the application;
    /// tests use unique IDs). The ID must be 1 to 40 characters of ASCII
    /// lowercase letters, digits and `-`, starting with a letter or digit.
    ///
    /// # Errors
    /// [`SingleInstanceError::InvalidName`] for an invalid ID, or
    /// [`SingleInstanceError::Io`] when the per-user location cannot be
    /// determined.
    pub fn new(app_id: &str) -> Result<Self, SingleInstanceError> {
        let valid = !app_id.is_empty()
            && app_id.len() <= MAX_APP_ID_LEN
            && app_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !app_id.starts_with('-');
        if !valid {
            return Err(SingleInstanceError::InvalidName);
        }
        Ok(Self {
            app_id: app_id.to_owned(),
            endpoint: platform::endpoint(app_id)?,
        })
    }

    /// The application ID.
    #[must_use]
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// The per-user lock file. It is never deleted by the application:
    /// deleting a lock file that another launch has open would allow two
    /// primaries.
    #[must_use]
    pub fn lock_path(&self) -> &std::path::Path {
        &self.endpoint.lock_path
    }
}

/// Outcome of [`acquire`].
#[derive(Debug)]
pub enum Startup {
    /// This process is the primary instance. Handle its own launch request,
    /// then call [`PrimaryInstance::serve`] or
    /// [`PrimaryInstance::serve_channel`] promptly: secondaries wait (up to
    /// their timeout) until the primary serves.
    Primary(Box<PrimaryInstance>),
    /// The request was forwarded to and acknowledged by the running primary;
    /// this process should exit with success.
    Forwarded,
}

/// Why the primary rejected a forwarded request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// Unknown protocol version or message kind (for example a different
    /// Sumi version is running).
    Unsupported,
    /// The request exceeds the size limits.
    TooLarge,
    /// The request has malformed fields.
    Malformed,
}

/// Single-instance errors.
#[derive(Debug, thiserror::Error)]
pub enum SingleInstanceError {
    /// The application ID is invalid.
    #[error("invalid single-instance application ID")]
    InvalidName,
    /// The lock file or local socket failed.
    #[error("single-instance I/O failed: {0}")]
    Io(#[from] io::Error),
    /// Another instance holds the lock but did not acknowledge the request in
    /// time.
    #[error("the running instance did not respond")]
    Unresponsive,
    /// The running instance rejected the request.
    #[error("the running instance rejected the request: {0:?}")]
    Rejected(RejectReason),
}

impl SingleInstanceError {
    /// Stable error code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidName => "host.single_instance.invalid_name",
            Self::Io(_) => "host.single_instance.io",
            Self::Unresponsive => "host.single_instance.unresponsive",
            Self::Rejected(_) => "host.single_instance.rejected",
        }
    }

    /// Localizable message key.
    #[must_use]
    pub fn message_key(&self) -> &'static str {
        match self {
            Self::InvalidName => "error.host.single_instance.invalid_name",
            Self::Io(_) => "error.host.single_instance.io",
            Self::Unresponsive => "error.host.single_instance.unresponsive",
            Self::Rejected(_) => "error.host.single_instance.rejected",
        }
    }

    /// Whether launching again may succeed.
    #[must_use]
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Unresponsive)
    }
}

/// Decides between primary and secondary for this launch, forwarding
/// `request` when another instance is already running.
///
/// `request` must already be resolved (see
/// [`parse_launch_args`](crate::launch::parse_launch_args)): it is forwarded
/// as is, and the primary rejects relative paths. `timeout` bounds the whole
/// forwarding attempt; use [`FORWARD_TIMEOUT`] unless testing.
///
/// # Errors
/// - [`SingleInstanceError::Unresponsive`] when the primary does not
///   acknowledge within `timeout`;
/// - [`SingleInstanceError::Rejected`] when the primary rejects the request;
/// - [`SingleInstanceError::Io`] when the lock file cannot be opened, the
///   request cannot be encoded, or the primary cannot listen.
pub fn acquire(
    name: &InstanceName,
    request: &LaunchRequest,
    timeout: Duration,
) -> Result<Startup, SingleInstanceError> {
    let deadline = Instant::now() + timeout;
    let frame = Arc::new(wire::encode_request(request)?);
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&name.endpoint.lock_path)?;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                return PrimaryInstance::bind(name.clone(), lock)
                    .map(|p| Startup::Primary(Box::new(p)));
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(SingleInstanceError::Unresponsive);
        }
        match forward_once(&name.endpoint.socket, &frame, remaining)? {
            Forward::Accepted => return Ok(Startup::Forwarded),
            Forward::Rejected(reason) => return Err(SingleInstanceError::Rejected(reason)),
            Forward::TimedOut => return Err(SingleInstanceError::Unresponsive),
            Forward::Unreachable => thread::sleep(RETRY_INTERVAL.min(remaining)),
        }
    }
}

enum Forward {
    Accepted,
    Rejected(RejectReason),
    Unreachable,
    TimedOut,
}

/// One forwarding attempt. The exchange runs on a helper thread because
/// named pipes have no I/O timeouts; on timeout the helper is abandoned (the
/// secondary process exits right after).
fn forward_once(
    socket: &SocketName,
    frame: &Arc<Vec<u8>>,
    timeout: Duration,
) -> io::Result<Forward> {
    let (tx, rx) = mpsc::sync_channel(1);
    let socket = socket.clone();
    let frame = Arc::clone(frame);
    thread::Builder::new()
        .name("sumi-instance-forward".into())
        .spawn(move || {
            let _ = tx.send(exchange(&socket, &frame, timeout));
        })?;
    Ok(match rx.recv_timeout(timeout) {
        Ok(outcome) => outcome,
        Err(mpsc::RecvTimeoutError::Timeout) => Forward::TimedOut,
        Err(mpsc::RecvTimeoutError::Disconnected) => Forward::Unreachable,
    })
}

fn exchange(socket: &SocketName, frame: &[u8], timeout: Duration) -> Forward {
    // The lock is held, so any failure before the reply is transient: the
    // primary is starting, busy, or exiting. The caller retries until its
    // deadline or until the lock becomes free.
    let Ok(name) = socket.to_name() else {
        return Forward::Unreachable;
    };
    let Ok(mut stream) = ConnectOptions::new()
        .name(name)
        .wait_mode(ConnectWaitMode::Timeout(timeout))
        .connect_sync()
    else {
        return Forward::Unreachable;
    };
    // Best effort: unsupported on Windows named pipes.
    let _ = stream.set_recv_timeout(Some(timeout));
    let _ = stream.set_send_timeout(Some(timeout));
    if stream
        .write_all(frame)
        .and_then(|()| stream.flush())
        .is_err()
    {
        return Forward::Unreachable;
    }
    let mut reply = [0u8; 1];
    match stream.read_exact(&mut reply) {
        Ok(()) => match Reply::from_byte(reply[0]) {
            Some(Reply::Accepted) => Forward::Accepted,
            Some(Reply::TooLarge) => Forward::Rejected(RejectReason::TooLarge),
            Some(Reply::Malformed) => Forward::Rejected(RejectReason::Malformed),
            Some(Reply::Unsupported) | None => Forward::Rejected(RejectReason::Unsupported),
        },
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Forward::TimedOut
        }
        Err(_) => Forward::Unreachable,
    }
}

/// The primary instance: holds the single-instance lock and the listening
/// socket. Dropping it without serving releases both.
pub struct PrimaryInstance {
    name: InstanceName,
    listener: Listener,
    lock: File,
}

impl fmt::Debug for PrimaryInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrimaryInstance")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl PrimaryInstance {
    fn bind(name: InstanceName, lock: File) -> Result<Self, SingleInstanceError> {
        if let Some(path) = name.endpoint.socket.file() {
            platform::remove_stale_socket(path)?;
        }
        // Right after a previous primary shut down, Windows may still hold
        // its pipe instance and refuse a new first instance with "access
        // denied"; that clears within moments, so retry briefly.
        let deadline = Instant::now() + REBIND_TIMEOUT;
        let listener = loop {
            match ListenerOptions::new()
                .name(name.endpoint.socket.to_name()?)
                .create_sync()
            {
                Ok(listener) => break listener,
                Err(e)
                    if e.kind() == io::ErrorKind::PermissionDenied && Instant::now() < deadline =>
                {
                    thread::sleep(RETRY_INTERVAL);
                }
                Err(e) => return Err(e.into()),
            }
        };
        Ok(Self {
            name,
            listener,
            lock,
        })
    }

    /// Starts accepting forwarded requests on a background thread. Each
    /// valid request is passed to `on_request` (from a per-connection
    /// thread) before the secondary is acknowledged; invalid requests are
    /// rejected and never reach `on_request`.
    ///
    /// # Errors
    /// Fails when the accept thread cannot be spawned.
    pub fn serve<F>(self, on_request: F) -> io::Result<InstanceServer>
    where
        F: Fn(LaunchRequest) + Send + Sync + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let socket = self.name.endpoint.socket.clone();
        let handler: Arc<dyn Fn(LaunchRequest) + Send + Sync> = Arc::new(on_request);
        let thread_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("sumi-instance-accept".into())
            .spawn(move || accept_loop(self, &thread_stop, &handler))?;
        Ok(InstanceServer {
            stop,
            socket,
            thread: Some(thread),
        })
    }

    /// Like [`serve`](Self::serve), delivering requests through a channel.
    ///
    /// # Errors
    /// Fails when the accept thread cannot be spawned.
    pub fn serve_channel(self) -> io::Result<(InstanceServer, mpsc::Receiver<LaunchRequest>)> {
        let (tx, rx) = mpsc::channel();
        let server = self.serve(move |request| {
            let _ = tx.send(request);
        })?;
        Ok((server, rx))
    }
}

fn accept_loop(
    primary: PrimaryInstance,
    stop: &AtomicBool,
    handler: &Arc<dyn Fn(LaunchRequest) + Send + Sync>,
) {
    let PrimaryInstance { listener, lock, .. } = primary;
    loop {
        let conn = listener.accept();
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match conn {
            Ok(stream) => {
                let handler = Arc::clone(handler);
                let spawned = thread::Builder::new()
                    .name("sumi-instance-conn".into())
                    .spawn(move || handle_connection(stream, handler.as_ref()));
                // If no thread can be spawned the connection is dropped and
                // the secondary retries.
                drop(spawned);
            }
            Err(_) => thread::sleep(RETRY_INTERVAL),
        }
    }
    // Remove the socket (Unix) before releasing the lock, so the next
    // primary never sees a live socket.
    drop(listener);
    drop(lock);
}

fn handle_connection(mut stream: Stream, handler: &(dyn Fn(LaunchRequest) + Send + Sync)) {
    // Best effort: unsupported on Windows named pipes.
    let _ = stream.set_recv_timeout(Some(SERVER_READ_TIMEOUT));
    let _ = stream.set_send_timeout(Some(SERVER_READ_TIMEOUT));
    match wire::read_request(&mut stream) {
        Ok(request) => {
            handler(request);
            let _ = wire::write_reply(&mut stream, Reply::Accepted);
        }
        Err(ReadError::Rejected(reply)) => {
            let _ = wire::write_reply(&mut stream, reply);
        }
        // Includes the wake-up connection made on shutdown.
        Err(ReadError::Io) => {}
    }
}

/// A serving primary instance. Dropping it stops accepting, removes the
/// socket and releases the single-instance lock.
#[derive(Debug)]
pub struct InstanceServer {
    stop: Arc<AtomicBool>,
    socket: SocketName,
    thread: Option<JoinHandle<()>>,
}

impl InstanceServer {
    /// Stops serving; same as dropping.
    pub fn shutdown(self) {}
}

impl Drop for InstanceServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking accept with a connection of our own.
        for _ in 0..20 {
            let woke = self.socket.to_name().and_then(|name| {
                ConnectOptions::new()
                    .name(name)
                    .wait_mode(ConnectWaitMode::Timeout(Duration::from_millis(200)))
                    .connect_sync()
            });
            if woke.is_ok() {
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        // The accept thread could not be woken; it is detached and exits
        // with the process.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU32;

    /// Removes the test's lock file when the test ends.
    struct Cleanup(PathBuf);

    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn unique_name(tag: &str) -> Result<(InstanceName, Cleanup), SingleInstanceError> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let name = InstanceName::new(&format!("sumiut-{tag}-{}-{n}", std::process::id()))?;
        let cleanup = Cleanup(name.lock_path().to_path_buf());
        Ok((name, cleanup))
    }

    fn abs(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    #[test]
    fn app_id_validation() {
        for bad in ["", "-x", "Sumi", "a b", "a/b", "a.b", &"x".repeat(41)] {
            assert!(
                matches!(
                    InstanceName::new(bad),
                    Err(SingleInstanceError::InvalidName)
                ),
                "{bad:?}"
            );
        }
        assert!(InstanceName::new("sumi").is_ok());
        assert!(InstanceName::new("sumi-test-123").is_ok());
    }

    #[test]
    fn error_codes_are_stable() {
        let e = SingleInstanceError::Unresponsive;
        assert_eq!(e.code(), "host.single_instance.unresponsive");
        assert_eq!(e.message_key(), "error.host.single_instance.unresponsive");
        assert!(e.retryable());
        assert!(!SingleInstanceError::Rejected(RejectReason::Malformed).retryable());
    }

    #[test]
    fn unresponsive_primary_times_out() -> Result<(), SingleInstanceError> {
        let (name, _cleanup) = unique_name("hang")?;
        let Startup::Primary(primary) = acquire(&name, &LaunchRequest::default(), FORWARD_TIMEOUT)?
        else {
            panic!("first launch must be primary");
        };
        // The primary holds the lock and the socket but never serves.
        let request = LaunchRequest {
            paths: vec![abs("x.md")],
            new_window: false,
        };
        let result = acquire(&name, &request, Duration::from_millis(300));
        assert!(
            matches!(result, Err(SingleInstanceError::Unresponsive)),
            "{result:?}"
        );
        drop(primary);
        Ok(())
    }

    #[test]
    fn primary_exit_releases_the_name() -> Result<(), SingleInstanceError> {
        let (name, _cleanup) = unique_name("release")?;
        for _ in 0..2 {
            let startup = acquire(&name, &LaunchRequest::default(), FORWARD_TIMEOUT)?;
            let Startup::Primary(primary) = startup else {
                panic!("expected primary");
            };
            let server = primary.serve(|_| {})?;
            drop(server);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn stale_socket_file_is_reclaimed() -> Result<(), SingleInstanceError> {
        let (name, _cleanup) = unique_name("stale")?;
        let Some(path) = name
            .endpoint
            .socket
            .file()
            .map(std::path::Path::to_path_buf)
        else {
            panic!("unix sockets are files");
        };
        // A socket file left behind by a crashed primary: bound, never
        // unlinked, nobody listening.
        drop(std::os::unix::net::UnixListener::bind(&path)?);
        assert!(path.exists());
        let startup = acquire(&name, &LaunchRequest::default(), FORWARD_TIMEOUT)?;
        let Startup::Primary(primary) = startup else {
            panic!("a stale socket must not block the primary");
        };
        let (server, requests) = primary.serve_channel()?;
        let request = LaunchRequest {
            paths: vec![abs("stale.md")],
            new_window: false,
        };
        assert!(matches!(
            acquire(&name, &request, FORWARD_TIMEOUT)?,
            Startup::Forwarded
        ));
        assert_eq!(requests.recv_timeout(FORWARD_TIMEOUT).ok(), Some(request));
        drop(server);
        assert!(!path.exists(), "socket removed on shutdown");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn non_socket_file_is_never_deleted() -> Result<(), SingleInstanceError> {
        let (name, _cleanup) = unique_name("occupied")?;
        let Some(path) = name
            .endpoint
            .socket
            .file()
            .map(std::path::Path::to_path_buf)
        else {
            panic!("unix sockets are files");
        };
        std::fs::write(&path, b"user data")?;
        let result = acquire(&name, &LaunchRequest::default(), FORWARD_TIMEOUT);
        assert!(
            matches!(result, Err(SingleInstanceError::Io(_))),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&path)?, b"user data");
        std::fs::remove_file(&path)?;
        Ok(())
    }

    #[test]
    fn malformed_frames_are_rejected_and_not_delivered() -> Result<(), SingleInstanceError> {
        let (name, _cleanup) = unique_name("malformed")?;
        let Startup::Primary(primary) = acquire(&name, &LaunchRequest::default(), FORWARD_TIMEOUT)?
        else {
            panic!("expected primary");
        };
        let (server, requests) = primary.serve_channel()?;
        // A relative path is malformed on the wire.
        let bad = LaunchRequest {
            paths: vec![PathBuf::from("relative.md")],
            new_window: false,
        };
        let result = acquire(&name, &bad, FORWARD_TIMEOUT);
        assert!(
            matches!(
                result,
                Err(SingleInstanceError::Rejected(RejectReason::Malformed))
            ),
            "{result:?}"
        );
        // Unknown protocol version.
        let socket = name.endpoint.socket.clone();
        let mut frame = wire::encode_request(&LaunchRequest::default())?;
        frame[4] = wire::VERSION + 1;
        let outcome = forward_once(&socket, &Arc::new(frame), FORWARD_TIMEOUT)?;
        assert!(matches!(
            outcome,
            Forward::Rejected(RejectReason::Unsupported)
        ));
        assert!(requests.try_recv().is_err());
        drop(server);
        Ok(())
    }
}
