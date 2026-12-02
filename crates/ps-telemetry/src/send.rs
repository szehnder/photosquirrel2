//! The one request a report is (spec `telemetry` "Restricted report request"; design D5).
//!
//! One HTTPS `POST` to the built-in address: user agent `PhotoSquirrel`, a JSON content type, no cookies, no query
//! string, no redirects, 15 s to connect and 30 s in all, and a response read to at most 1 KiB and ignored. The
//! transport (`ureq`) adds the headers HTTP itself needs (host, content length) and its own defaults for the rest;
//! the exact set it sends is asserted by the service test `scenario_telemetry_request_carries_no_identifiers`
//! against a loopback server, and listed in `docs/telemetry.md`. The sender's IP address is visible to the network
//! and to the collector's host while the request travels; it is not stored.

use std::io::Read;
use std::time::Duration;

/// The product name: the whole user agent.
pub const USER_AGENT: &str = "PhotoSquirrel";
/// The loopback-only test server override, as for updates.
pub const SERVER_ENV: &str = "PHOTOSQUIRREL_TELEMETRY_SERVER";

/// Where reports go: a base address. Built from the built-in constant or the loopback override only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    base: String,
}

impl Endpoint {
    /// The address to use, or `None` when reports cannot be sent.
    ///
    /// - A loopback override (`http://127.0.0.1:<port>`, any build) wins; any other override is refused.
    /// - Otherwise only a release build uses `built_in`, and only when it is set (an `https://` address).
    pub fn resolve(
        release_build: bool,
        built_in: &str,
        override_env: Option<&str>,
    ) -> Option<Self> {
        if let Some(over) = override_env.filter(|o| !o.is_empty()) {
            return is_loopback(over).then(|| Self {
                base: over.trim_end_matches('/').to_owned(),
            });
        }
        (release_build && built_in.starts_with("https://") && !built_in.contains(['?', '#'])).then(
            || Self {
                base: built_in.trim_end_matches('/').to_owned(),
            },
        )
    }

    /// The endpoint of this process: the built-in address and the override from the environment.
    pub fn this_build(release_build: bool) -> Option<Self> {
        Self::resolve(
            release_build,
            crate::BUILT_IN_ENDPOINT,
            std::env::var(SERVER_ENV).ok().as_deref(),
        )
    }

    /// An endpoint for tests that record requests instead of opening a socket.
    pub fn for_tests(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn report_url(&self) -> String {
        format!("{}/v1/report", self.base)
    }

    pub fn crash_url(&self) -> String {
        format!("{}/v1/crash", self.base)
    }
}

/// `http://127.0.0.1:<port>` and nothing else.
pub fn is_loopback(url: &str) -> bool {
    url.trim_end_matches('/')
        .strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("could not reach the telemetry server: {0}")]
    Network(String),
}

/// What the sender does with the network. Tests substitute a recorder.
pub trait Transport: Send + Sync {
    /// `POST` `body` to `url` and return the status code. Redirects are not followed (a 3xx is returned as is).
    fn post(&self, url: &str, body: &str) -> Result<u16, SendError>;
}

/// The real transport: blocking `ureq` with rustls and the platform's verifier.
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    pub fn new() -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(30)))
            // Plain HTTP only reaches the loopback test server (`Endpoint` refuses every other address).
            .https_only(false)
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl Transport for Http {
    fn post(&self, url: &str, body: &str) -> Result<u16, SendError> {
        let mut resp = self
            .agent
            .post(url)
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(|e| SendError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        // At most 1 KiB of the answer is read, and it changes nothing.
        let mut sink = Vec::new();
        let _ = resp
            .body_mut()
            .as_reader()
            .take(1024)
            .read_to_end(&mut sink);
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_overrides_are_accepted() {
        assert!(is_loopback("http://127.0.0.1:8080"));
        assert!(!is_loopback("http://example.com:8080"));
        assert!(!is_loopback("http://127.0.0.1.evil.test:80"));
        assert!(!is_loopback("https://127.0.0.1:8080"));
        assert!(Endpoint::resolve(true, "", Some("http://example.com")).is_none());
        assert!(Endpoint::resolve(false, "https://x.test", Some("http://127.0.0.1:9")).is_some());
    }

    #[test]
    fn the_built_in_address_is_used_by_release_builds_only_and_only_when_set() {
        assert!(Endpoint::resolve(true, "", None).is_none());
        assert!(Endpoint::resolve(false, "https://t.example.test", None).is_none());
        assert!(Endpoint::resolve(true, "http://t.example.test", None).is_none());
        let e = Endpoint::resolve(true, "https://t.example.test/", None).unwrap();
        assert_eq!(e.report_url(), "https://t.example.test/v1/report");
    }

    #[test]
    fn this_version_has_no_address() {
        assert_eq!(
            crate::BUILT_IN_ENDPOINT,
            "",
            "the owner binds a hostname later"
        );
    }
}
