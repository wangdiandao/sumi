//! HTTP transport boundary.
//!
//! Everything in this crate talks to the network through [`Transport`], so
//! tests run fully offline with a fake. [`UreqTransport`] is the production
//! implementation (`ureq` with rustls, `docs/architecture.md#tech-stack`).
//!
//! Requests carry only a generic client identity (`Sumi/<version>`) and the
//! URL; no document content, user identity or usage data is ever sent
//! (`docs/design/quality.md#network-privacy`).

use crate::NetError;
use std::fmt;
use std::io::Read;
use std::time::Duration;

/// `User-Agent` sent with every request: a generic client name and version.
pub const USER_AGENT: &str = concat!("Sumi/", env!("CARGO_PKG_VERSION"));

/// A GET request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// Absolute `https://` URL.
    pub url: String,
    /// `Accept` header value, if any.
    pub accept: Option<&'static str>,
}

impl HttpRequest {
    /// A GET request for `url`.
    #[must_use]
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            accept: None,
        }
    }

    /// Sets the `Accept` header.
    #[must_use]
    pub fn accept(mut self, value: &'static str) -> Self {
        self.accept = Some(value);
        self
    }
}

/// A response whose body is streamed.
pub struct HttpResponse {
    /// HTTP status code (redirects already followed).
    pub status: u16,
    /// Announced body length, if known.
    pub content_length: Option<u64>,
    /// Body stream.
    pub body: Box<dyn Read + Send>,
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("content_length", &self.content_length)
            .finish_non_exhaustive()
    }
}

/// Performs HTTP GET requests.
///
/// Implementations follow redirects, report every final status (including
/// 4xx / 5xx) as a response, and map connection failures to
/// [`NetError::Transport`].
pub trait Transport: Send + Sync {
    /// Sends `request` and returns the response head with a streaming body.
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, NetError>;
}

/// Rejects anything but `https://` URLs.
pub(crate) fn require_https(url: &str) -> Result<(), NetError> {
    let is_https = url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"));
    if is_https && url.len() > 8 {
        Ok(())
    } else {
        Err(NetError::InsecureUrl {
            url: url.to_owned(),
        })
    }
}

/// Production transport over `ureq` + rustls.
///
/// HTTPS only (redirects included), at most 10 redirects, connection timeout
/// 15 s, response-head timeout 30 s, and a 60 s per-read stall timeout so a
/// silent connection cannot pin a download forever.
#[derive(Debug, Clone)]
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    /// Creates the transport with the default timeouts.
    #[must_use]
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(10)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for UreqTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, NetError> {
        require_https(&request.url)?;
        let mut builder = self.agent.get(&request.url);
        if let Some(accept) = request.accept {
            builder = builder.header("Accept", accept);
        }
        let response = builder.call().map_err(|e| NetError::Transport {
            url: request.url.clone(),
            message: e.to_string(),
        })?;
        let status = response.status().as_u16();
        let body = response.into_body();
        let content_length = body.content_length();
        Ok(HttpResponse {
            status,
            content_length,
            body: Box::new(body.into_reader()),
        })
    }
}
