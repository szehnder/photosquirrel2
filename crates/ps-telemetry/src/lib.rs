//! Opt-in anonymous health and crash reports (spec `telemetry`; ADR-0130, ADR-0137, ADR-0138).
//!
//! An I/O crate (ADR-0003): blocking HTTPS on the caller's thread, no async runtime, no UI. Behind the
//! `ps-service` facade. This crate holds everything that can leave the machine in one place:
//!
//! - [`schema`]: the closed types of a report, and the only serializer.
//! - [`system`]: the OS, architecture and Linux distribution fields, and the environment overrides.
//! - [`store`]: the queue, the sent log and the state, in the telemetry folder (the app's own files).
//! - [`send`]: the one restricted `POST`.
//! - [`crash`]: the panic hook and its report. [`symbolicate`] resolves a report's offsets (owner's machine).
//!
//! Nothing here decides *whether* to report: `ps-service` checks the user's choice, the environment and the build
//! kind before it calls anything in this crate.

pub mod crash;
pub mod schema;
pub mod send;
pub mod store;
pub mod symbolicate;
pub mod system;

/// The address reports are sent to (one named constant, spec "Reports wait for a collector address").
///
/// **Empty in this version: the project has no collector hostname yet.** While it is empty (and no loopback test
/// override is set) the app records nothing it would send and sends nothing, even if the user turned reports on.
/// The owner binds a hostname later and sets it here, as `https://<hostname>` with no path (design.md decision 2).
pub const BUILT_IN_ENDPOINT: &str = "";
