//! Host capability adapters for Sumi.
//!
//! This crate is the boundary between the editing core and the operating
//! system (`docs/architecture.md#host-capabilities`). It has no GPUI
//! dependency and depends on no other Sumi crate.
//!
//! Current contents:
//!
//! - [`launch`]: launch-argument parsing
//!   (`docs/design/product.md#launch-arguments-file-associations`): zero or
//!   more file or folder paths, relative paths resolved against the launching
//!   working directory, plus the internal "new window" argument used by the
//!   Windows jump list.
//! - [`single_instance`]: the single-instance lock and argument forwarding over
//!   an `interprocess` local socket / named pipe (stack adaptation A12,
//!   `docs/architecture.md#a12`).
//! - [`contract`]: the typed request / response / error contract of the
//!   logical host capabilities
//!   (`docs/design/workspace.md#logical-host-capabilities`,
//!   `docs/design/workspace.md#errors-subscriptions`).
//! - [`process`]: running external processes (Pandoc with arguments, shell
//!   command lines with a UTF-8 code page on Windows) with timeout and
//!   cancellation (`docs/design/quality.md#external-processes`).
//!
//! Platform specifics live under `src/platform/{windows,macos,linux}/`.
//!
//! # Bootstrap
//!
//! ```no_run
//! use sumi_host::launch::parse_launch_args;
//! use sumi_host::single_instance::{InstanceName, Startup, acquire};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let cwd = std::env::current_dir()?;
//! let parsed = parse_launch_args(std::env::args_os().skip(1), &cwd);
//! let name = InstanceName::new("sumi")?;
//! match acquire(&name, &parsed.request, sumi_host::single_instance::FORWARD_TIMEOUT)? {
//!     Startup::Forwarded => return Ok(()), // exit successfully
//!     Startup::Primary(primary) => {
//!         let (_server, requests) = primary.serve_channel()?;
//!         // Open `parsed.request` here, then handle `requests` on the UI side.
//!         # drop(requests);
//!     }
//! }
//! # Ok(())
//! # }
//! ```

pub mod contract;
pub mod launch;
mod platform;
pub mod process;
pub mod single_instance;
mod wire;

pub use contract::{
    Capability, Envelope, ErrorCode, HostError, HostRequest, HostResponse, RawEnvelope, Rejection,
    RequestId, SenderId, SenderRegistry, validate_envelope,
};
pub use launch::{LaunchRequest, NEW_WINDOW_ARG, ParsedLaunch, parse_launch_args};
pub use single_instance::{
    FORWARD_TIMEOUT, InstanceName, InstanceServer, PrimaryInstance, RejectReason,
    SingleInstanceError, Startup, acquire,
};
