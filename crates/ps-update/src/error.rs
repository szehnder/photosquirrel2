use std::io;

/// Why a check, download or install did not happen. The messages are shown to the user as they are.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("updates are off in developer builds")]
    DeveloperBuild,
    #[error("could not reach the update server: {0}")]
    Network(String),
    #[error("the update server answered {0}")]
    Status(u16),
    #[error("redirect to an untrusted host ({0})")]
    UntrustedRedirect(String),
    #[error("too many redirects")]
    TooManyRedirects,
    #[error("the update address must use https ({0})")]
    Insecure(String),
    #[error("the response is larger than the expected {0} bytes")]
    TooLarge(u64),
    #[error("update manifest signature is not valid")]
    BadSignature,
    #[error("the update manifest cannot be read: {0}")]
    BadManifest(String),
    #[error("downloaded update does not match its signature")]
    Mismatch,
    #[error("not enough disk space for the update: {needed} bytes needed, {available} free")]
    NoSpace { needed: u64, available: u64 },
    #[error("{0} is not a valid test server address (only http://127.0.0.1:<port> is accepted)")]
    BadServerOverride(String),
    #[error("postponed: PhotoSquirrel is still running")]
    StillRunning,
    #[error("{0}")]
    Failed(String),
    /// The installed program did not report the expected name and version.
    #[error("{0}")]
    VersionMismatch(String),
    /// macOS refused to replace the app; the verified update was saved to this file instead.
    #[error("macOS did not allow PhotoSquirrel to replace itself; the update is saved in {}", .0.display())]
    Fallback(std::path::PathBuf),
    /// Test hook: the helper stopped as if killed.
    #[error("stopped")]
    Stopped,
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Why an update step failed, as one short closed code (spec `telemetry` "Closed reason classes"). Never carries
/// text: a class is all that may leave the machine about a failure, and only after an opt-in (ADR-0130).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ReasonClass {
    Network,
    HttpStatus,
    UntrustedRedirect,
    Signature,
    HashMismatch,
    NoSpace,
    OsRefused,
    VersionCheck,
    StartFailed,
    User,
    Io,
    #[default]
    Other,
}

impl ReasonClass {
    /// Every class, in documentation order.
    pub const ALL: [ReasonClass; 12] = [
        ReasonClass::Network,
        ReasonClass::HttpStatus,
        ReasonClass::UntrustedRedirect,
        ReasonClass::Signature,
        ReasonClass::HashMismatch,
        ReasonClass::NoSpace,
        ReasonClass::OsRefused,
        ReasonClass::VersionCheck,
        ReasonClass::StartFailed,
        ReasonClass::User,
        ReasonClass::Io,
        ReasonClass::Other,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ReasonClass::Network => "network",
            ReasonClass::HttpStatus => "http_status",
            ReasonClass::UntrustedRedirect => "untrusted_redirect",
            ReasonClass::Signature => "signature",
            ReasonClass::HashMismatch => "hash_mismatch",
            ReasonClass::NoSpace => "no_space",
            ReasonClass::OsRefused => "os_refused",
            ReasonClass::VersionCheck => "version_check",
            ReasonClass::StartFailed => "start_failed",
            ReasonClass::User => "user",
            ReasonClass::Io => "io",
            ReasonClass::Other => "other",
        }
    }
}

impl UpdateError {
    /// The class of this error. An exhaustive `match`: a new variant does not compile until it has a class.
    pub fn class(&self) -> ReasonClass {
        match self {
            UpdateError::Network(_) => ReasonClass::Network,
            UpdateError::Status(_) => ReasonClass::HttpStatus,
            UpdateError::UntrustedRedirect(_)
            | UpdateError::TooManyRedirects
            | UpdateError::Insecure(_) => ReasonClass::UntrustedRedirect,
            UpdateError::BadSignature | UpdateError::BadManifest(_) => ReasonClass::Signature,
            UpdateError::Mismatch | UpdateError::TooLarge(_) => ReasonClass::HashMismatch,
            UpdateError::NoSpace { .. } => ReasonClass::NoSpace,
            UpdateError::Fallback(_) => ReasonClass::OsRefused,
            UpdateError::VersionMismatch(_) => ReasonClass::VersionCheck,
            UpdateError::Io(_) => ReasonClass::Io,
            UpdateError::DeveloperBuild
            | UpdateError::BadServerOverride(_)
            | UpdateError::StillRunning
            | UpdateError::Failed(_)
            | UpdateError::Stopped => ReasonClass::Other,
        }
    }
}
