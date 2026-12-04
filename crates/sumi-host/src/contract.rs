//! Typed request / response / error contract of the logical host
//! capabilities.
//!
//! Specification: `docs/design/workspace.md#logical-host-capabilities` and
//! `docs/design/workspace.md#errors-subscriptions`; architecture:
//! `docs/architecture.md#host-capabilities`.
//!
//! The boundary is an in-process typed Rust API, but authorization and data
//! validation are not skipped:
//!
//! - every response carries the `requestId` and either success data or a
//!   [`HostError`] with a stable [`ErrorCode`], a localizable `messageKey`,
//!   `retryable` and the necessary details;
//! - unknown request types, malformed fields and invalid senders are always
//!   rejected ([`validate_envelope`]); there is no best-effort fallback;
//! - underlying exception objects never cross the boundary: details are
//!   plain key/value strings meant for diagnostics, never document content.
//!
//! Concrete capability payloads are added with the capabilities themselves;
//! this module only fixes the envelope, the error model and validation.

use std::fmt;
use std::num::NonZeroU64;
use std::path::Path;

/// A logical host capability (one row of the capability table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// Open a document: user-authorized path or dialog request →
    /// bytes, fileInfo, diskBaseline.
    OpenDocument,
    /// Save a document: document identity, target and content → write
    /// result, modification time, or error.
    SaveDocument,
    /// Watch: authorized root and filter rules → path changes with event
    /// sequence numbers.
    Watch,
    /// Read an attachment: authorization context and resource reference →
    /// data / media info or rejection.
    ReadAttachment,
    /// Settings read/write: scope, schema version, key/value → effective
    /// settings, diagnostics.
    Settings,
    /// Export: frozen document snapshot, profile, target → jobId and status
    /// events.
    Export,
    /// Cancel a task: jobId, requestId → accepted / finished status.
    CancelTask,
    /// Window operation: current window identity and enumerated action →
    /// success or platform rejection.
    WindowOperation,
    /// Open externally: validated URL / file and proof of user action →
    /// success or error.
    OpenExternally,
}

impl Capability {
    /// All capabilities, in specification table order.
    pub const ALL: [Self; 9] = [
        Self::OpenDocument,
        Self::SaveDocument,
        Self::Watch,
        Self::ReadAttachment,
        Self::Settings,
        Self::Export,
        Self::CancelTask,
        Self::WindowOperation,
        Self::OpenExternally,
    ];

    /// Stable wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenDocument => "openDocument",
            Self::SaveDocument => "saveDocument",
            Self::Watch => "watch",
            Self::ReadAttachment => "readAttachment",
            Self::Settings => "settings",
            Self::Export => "export",
            Self::CancelTask => "cancelTask",
            Self::WindowOperation => "windowOperation",
            Self::OpenExternally => "openExternally",
        }
    }

    /// Parses a wire name exactly (case-sensitive, no aliases).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == name)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Request identity (`requestId`); never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(NonZeroU64);

impl RequestId {
    /// Wraps a raw ID; `None` for zero.
    #[must_use]
    pub fn new(raw: u64) -> Option<Self> {
        NonZeroU64::new(raw).map(Self)
    }

    /// The raw ID.
    #[must_use]
    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// Sender identity: the window that issued the request; never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SenderId(NonZeroU64);

impl SenderId {
    /// Wraps a raw ID; `None` for zero.
    #[must_use]
    pub fn new(raw: u64) -> Option<Self> {
        NonZeroU64::new(raw).map(Self)
    }

    /// The raw ID.
    #[must_use]
    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// Stable error codes of the host boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Unknown request (message) type.
    UnknownRequest,
    /// A field is missing or malformed.
    MalformedField,
    /// The sender is unknown or no longer valid (for example a closed
    /// window).
    InvalidSender,
    /// The request lacks the required authorization (user-authorized path,
    /// proof of user action, workspace authorization context).
    Unauthorized,
    /// The target does not exist.
    NotFound,
    /// The operating system denied access.
    PermissionDenied,
    /// The target already exists.
    AlreadyExists,
    /// The target changed since the caller's baseline.
    Conflict,
    /// Other I/O failure.
    Io,
    /// The operation exceeded its deadline.
    Timeout,
    /// The operation was cancelled.
    Cancelled,
    /// The platform rejected the operation.
    PlatformRejected,
    /// The operation is not supported on this platform.
    Unsupported,
}

impl ErrorCode {
    /// Stable code string.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownRequest => "host.unknown_request",
            Self::MalformedField => "host.malformed_field",
            Self::InvalidSender => "host.invalid_sender",
            Self::Unauthorized => "host.unauthorized",
            Self::NotFound => "host.not_found",
            Self::PermissionDenied => "host.permission_denied",
            Self::AlreadyExists => "host.already_exists",
            Self::Conflict => "host.conflict",
            Self::Io => "host.io",
            Self::Timeout => "host.timeout",
            Self::Cancelled => "host.cancelled",
            Self::PlatformRejected => "host.platform_rejected",
            Self::Unsupported => "host.unsupported",
        }
    }

    /// Default localizable message key.
    #[must_use]
    pub fn message_key(self) -> &'static str {
        match self {
            Self::UnknownRequest => "error.host.unknown_request",
            Self::MalformedField => "error.host.malformed_field",
            Self::InvalidSender => "error.host.invalid_sender",
            Self::Unauthorized => "error.host.unauthorized",
            Self::NotFound => "error.host.not_found",
            Self::PermissionDenied => "error.host.permission_denied",
            Self::AlreadyExists => "error.host.already_exists",
            Self::Conflict => "error.host.conflict",
            Self::Io => "error.host.io",
            Self::Timeout => "error.host.timeout",
            Self::Cancelled => "error.host.cancelled",
            Self::PlatformRejected => "error.host.platform_rejected",
            Self::Unsupported => "error.host.unsupported",
        }
    }

    /// Whether retrying the same request may succeed by default.
    #[must_use]
    pub fn default_retryable(self) -> bool {
        matches!(self, Self::Io | Self::Timeout)
    }

    /// Maps an I/O error kind to a code (the error object itself is not
    /// exposed).
    #[must_use]
    pub fn from_io_kind(kind: std::io::ErrorKind) -> Self {
        use std::io::ErrorKind as K;
        match kind {
            K::NotFound => Self::NotFound,
            K::PermissionDenied => Self::PermissionDenied,
            K::AlreadyExists => Self::AlreadyExists,
            K::TimedOut => Self::Timeout,
            K::Unsupported => Self::Unsupported,
            _ => Self::Io,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error part of a host response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError {
    /// Stable code.
    pub code: ErrorCode,
    /// Localizable message key.
    pub message_key: &'static str,
    /// Whether retrying may succeed.
    pub retryable: bool,
    /// Necessary details as key/value pairs, in insertion order (for
    /// example `("field", "path")`). Never document content.
    pub details: Vec<(String, String)>,
}

impl HostError {
    /// An error with the code's default message key and retryability.
    #[must_use]
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            message_key: code.message_key(),
            retryable: code.default_retryable(),
            details: Vec::new(),
        }
    }

    /// Adds a detail.
    #[must_use]
    pub fn with_detail(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.details.push((key.into(), value.into()));
        self
    }

    /// Overrides retryability.
    #[must_use]
    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    /// [`ErrorCode::MalformedField`] naming the field and the reason.
    #[must_use]
    pub fn malformed(field: &str, reason: &str) -> Self {
        Self::new(ErrorCode::MalformedField)
            .with_detail("field", field)
            .with_detail("reason", reason)
    }

    /// Converts an I/O error by kind only; the OS error object is dropped.
    #[must_use]
    pub fn from_io(error: &std::io::Error) -> Self {
        Self::new(ErrorCode::from_io_kind(error.kind()))
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code.as_str())
    }
}

impl std::error::Error for HostError {}

/// A validated request: identity, sender and typed payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRequest<P> {
    /// Request identity.
    pub request_id: RequestId,
    /// Issuing window.
    pub sender: SenderId,
    /// Capability-specific payload.
    pub payload: P,
}

/// A response: always carries the `requestId`; success data or an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostResponse<T> {
    /// Identity of the request this answers.
    pub request_id: RequestId,
    /// Success data or error.
    pub result: Result<T, HostError>,
}

impl<T> HostResponse<T> {
    /// A success response.
    #[must_use]
    pub fn ok(request_id: RequestId, data: T) -> Self {
        Self {
            request_id,
            result: Ok(data),
        }
    }

    /// An error response.
    #[must_use]
    pub fn err(request_id: RequestId, error: HostError) -> Self {
        Self {
            request_id,
            result: Err(error),
        }
    }

    /// The `success` flag.
    #[must_use]
    pub fn success(&self) -> bool {
        self.result.is_ok()
    }
}

/// An unvalidated request envelope as it arrives at the boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEnvelope<'a> {
    /// Raw `requestId`; must be present and non-zero.
    pub request_id: Option<u64>,
    /// Raw sender (window) identity; must be present, non-zero and live.
    pub sender: Option<u64>,
    /// Request type; must name a known [`Capability`] exactly.
    pub capability: &'a str,
}

/// A validated envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Envelope {
    /// Request identity.
    pub request_id: RequestId,
    /// Issuing window.
    pub sender: SenderId,
    /// Requested capability.
    pub capability: Capability,
}

impl Envelope {
    /// Attaches a validated payload.
    #[must_use]
    pub fn with_payload<P>(self, payload: P) -> HostRequest<P> {
        HostRequest {
            request_id: self.request_id,
            sender: self.sender,
            payload,
        }
    }
}

/// A rejected envelope. `request_id` is `None` only when the envelope's own
/// `requestId` was missing or invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    /// The request identity, when valid.
    pub request_id: Option<RequestId>,
    /// Why it was rejected.
    pub error: HostError,
}

impl Rejection {
    /// The rejection as a response, when the request identity is known.
    #[must_use]
    pub fn into_response<T>(self) -> Option<HostResponse<T>> {
        self.request_id.map(|id| HostResponse::err(id, self.error))
    }
}

/// Answers whether a sender is currently valid (for example, an open window).
pub trait SenderRegistry {
    /// True when `sender` may issue requests.
    fn is_live(&self, sender: SenderId) -> bool;
}

impl<F: Fn(SenderId) -> bool> SenderRegistry for F {
    fn is_live(&self, sender: SenderId) -> bool {
        self(sender)
    }
}

/// Validates an envelope: `requestId` first (so later rejections can be
/// answered), then the sender, then the request type.
///
/// # Errors
/// - missing or zero `requestId` → [`ErrorCode::MalformedField`] without a
///   request identity;
/// - missing, zero or not-live sender → [`ErrorCode::InvalidSender`];
/// - unknown request type → [`ErrorCode::UnknownRequest`].
pub fn validate_envelope(
    raw: &RawEnvelope<'_>,
    senders: &impl SenderRegistry,
) -> Result<Envelope, Rejection> {
    let Some(request_id) = raw.request_id.and_then(RequestId::new) else {
        return Err(Rejection {
            request_id: None,
            error: HostError::malformed("requestId", "missing or zero"),
        });
    };
    let reject = |error| Rejection {
        request_id: Some(request_id),
        error,
    };
    let sender = match raw.sender.and_then(SenderId::new) {
        Some(sender) if senders.is_live(sender) => sender,
        _ => return Err(reject(HostError::new(ErrorCode::InvalidSender))),
    };
    let Some(capability) = Capability::parse(raw.capability) else {
        return Err(reject(HostError::new(ErrorCode::UnknownRequest)));
    };
    Ok(Envelope {
        request_id,
        sender,
        capability,
    })
}

/// Field validation helpers for capability payloads.
pub mod field {
    use super::{HostError, Path};

    /// The path must be absolute and non-empty.
    ///
    /// # Errors
    /// [`ErrorCode::MalformedField`](super::ErrorCode::MalformedField).
    pub fn absolute_path(name: &str, path: &Path) -> Result<(), HostError> {
        if path.as_os_str().is_empty() {
            return Err(HostError::malformed(name, "empty"));
        }
        if !path.is_absolute() {
            return Err(HostError::malformed(name, "not absolute"));
        }
        Ok(())
    }

    /// The string must be non-empty.
    ///
    /// # Errors
    /// [`ErrorCode::MalformedField`](super::ErrorCode::MalformedField).
    pub fn non_empty(name: &str, value: &str) -> Result<(), HostError> {
        if value.is_empty() {
            return Err(HostError::malformed(name, "empty"));
        }
        Ok(())
    }

    /// The value must be one of `allowed` (enumerated fields such as window
    /// actions or settings scopes).
    ///
    /// # Errors
    /// [`ErrorCode::MalformedField`](super::ErrorCode::MalformedField).
    pub fn one_of<'a>(name: &str, value: &str, allowed: &[&'a str]) -> Result<&'a str, HostError> {
        allowed
            .iter()
            .copied()
            .find(|a| *a == value)
            .ok_or_else(|| HostError::malformed(name, "unknown value"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn live(sender: SenderId) -> bool {
        sender.get() == 7
    }

    fn raw(request_id: Option<u64>, sender: Option<u64>, capability: &str) -> RawEnvelope<'_> {
        RawEnvelope {
            request_id,
            sender,
            capability,
        }
    }

    #[test]
    fn capability_names_round_trip_and_are_exact() {
        for c in Capability::ALL {
            assert_eq!(Capability::parse(c.as_str()), Some(c));
        }
        assert_eq!(Capability::parse("OpenDocument"), None);
        assert_eq!(Capability::parse("open_document"), None);
        assert_eq!(Capability::parse(""), None);
    }

    #[test]
    fn valid_envelope() {
        let env = validate_envelope(&raw(Some(1), Some(7), "saveDocument"), &live);
        assert_eq!(
            env,
            Ok(Envelope {
                request_id: RequestId::new(1).unwrap_or_else(|| unreachable!()),
                sender: SenderId::new(7).unwrap_or_else(|| unreachable!()),
                capability: Capability::SaveDocument,
            })
        );
    }

    #[test]
    fn missing_or_zero_request_id_is_malformed_without_identity() {
        for id in [None, Some(0)] {
            let Err(rej) = validate_envelope(&raw(id, Some(7), "watch"), &live) else {
                panic!("must reject");
            };
            assert_eq!(rej.request_id, None);
            assert_eq!(rej.error.code, ErrorCode::MalformedField);
            assert_eq!(rej.error.message_key, "error.host.malformed_field");
            assert!(!rej.error.retryable);
            assert_eq!(
                rej.error.details,
                vec![
                    ("field".to_owned(), "requestId".to_owned()),
                    ("reason".to_owned(), "missing or zero".to_owned()),
                ]
            );
            assert!(rej.into_response::<()>().is_none());
        }
    }

    #[test]
    fn invalid_senders_are_rejected() {
        for sender in [None, Some(0), Some(8)] {
            let Err(rej) = validate_envelope(&raw(Some(3), sender, "watch"), &live) else {
                panic!("must reject");
            };
            assert_eq!(rej.request_id, RequestId::new(3));
            assert_eq!(rej.error.code, ErrorCode::InvalidSender);
            let Some(resp) = rej.into_response::<()>() else {
                panic!("identity known");
            };
            assert!(!resp.success());
            assert_eq!(resp.request_id.get(), 3);
        }
    }

    #[test]
    fn unknown_request_types_are_rejected() {
        let Err(rej) = validate_envelope(&raw(Some(4), Some(7), "runShell"), &live) else {
            panic!("must reject");
        };
        assert_eq!(rej.error.code, ErrorCode::UnknownRequest);
        assert_eq!(rej.error.code.as_str(), "host.unknown_request");
    }

    #[test]
    fn error_defaults_and_io_mapping() {
        assert!(HostError::new(ErrorCode::Io).retryable);
        assert!(HostError::new(ErrorCode::Timeout).retryable);
        assert!(!HostError::new(ErrorCode::Unauthorized).retryable);
        assert!(!HostError::new(ErrorCode::Io).retryable(false).retryable);
        let e = HostError::from_io(&std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(e.code, ErrorCode::NotFound);
        assert!(e.details.is_empty());
        assert_eq!(e.to_string(), "host.not_found");
    }

    #[test]
    fn field_validators() {
        let abs = if cfg!(windows) { "C:\\a.md" } else { "/a.md" };
        assert!(field::absolute_path("path", Path::new(abs)).is_ok());
        assert_eq!(
            field::absolute_path("path", Path::new("a.md")).map_err(|e| e.code),
            Err(ErrorCode::MalformedField)
        );
        assert!(field::absolute_path("path", Path::new("")).is_err());
        assert!(field::non_empty("key", "").is_err());
        assert_eq!(
            field::one_of("action", "close", &["minimize", "close"]),
            Ok("close")
        );
        assert!(field::one_of("action", "Close", &["minimize", "close"]).is_err());
    }

    #[test]
    fn responses_carry_request_id() {
        let id = RequestId::new(9).unwrap_or_else(|| unreachable!());
        let ok = HostResponse::ok(id, 5u8);
        assert!(ok.success());
        let err: HostResponse<u8> = HostResponse::err(id, HostError::new(ErrorCode::Cancelled));
        assert!(!err.success());
        assert_eq!(err.request_id, id);
    }
}
