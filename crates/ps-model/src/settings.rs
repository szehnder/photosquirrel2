//! User settings shared by the app and the CLI (spec `settings`, ADR-0031).
//!
//! Plain data with serde defaults on every level, so older files load (missing keys take defaults) and newer
//! keys survive in memory. The file format is TOML (`ps-service::settings` reads and writes it). **No secrets
//! live here**: AI providers are referenced by id and keychain account name only (ADR-0031).
//!
//! Not glob re-exported from the crate root: use `ps_model::settings::Settings`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ClassifierSettings;

/// Current `settings_version`. Bump with a migration in `ps-service::settings` when a field changes meaning.
/// Version 2 (ADR-0047): hosted consent is `ai.consent`, bound to a provider and a host; version 1's
/// `ai.hosted_consent = true` is ignored (consent must be given again). Version 3 (ADR-0052):
/// `scanning.include_hidden` defaults to on; version 2's value was never honoured and becomes `true`. Version 4
/// (ADR-0124): `[updates]`, whose mode stays undecided until the user answers the update question. Version 5
/// (ADR-0130): `[telemetry]`, undecided and off until the user chooses.
pub const SETTINGS_VERSION: u32 = 5;

/// Everything the user can set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub settings_version: u32,
    pub general: General,
    pub appearance: Appearance,
    pub scanning: Scanning,
    pub ai: Ai,
    pub export: Export,
    pub updates: Updates,
    pub review: Review,
    pub telemetry: Telemetry,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            settings_version: SETTINGS_VERSION,
            general: General::default(),
            appearance: Appearance::default(),
            scanning: Scanning::default(),
            ai: Ai::default(),
            export: Export::default(),
            updates: Updates::default(),
            review: Review::default(),
            telemetry: Telemetry::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// Offer to resume an interrupted scan at start-up (ADR-0008).
    pub offer_resume: bool,
    /// Pause running scans while on battery power.
    pub pause_on_battery: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            offer_resume: true,
            pause_on_battery: false,
        }
    }
}

/// Light or dark interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSetting {
    /// Graphite dark, the photo-first default (ADR-0028).
    #[default]
    Dark,
    Light,
    /// Follow the operating system.
    System,
}

impl ThemeSetting {
    pub const ALL: [ThemeSetting; 3] = [
        ThemeSetting::Dark,
        ThemeSetting::Light,
        ThemeSetting::System,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ThemeSetting::Dark => "dark",
            ThemeSetting::Light => "light",
            ThemeSetting::System => "system",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeSetting::Dark => "Graphite dark",
            ThemeSetting::Light => "Graphite light",
            ThemeSetting::System => "Match system",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }
}

/// Whether the interface animates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionSetting {
    /// Follow the operating system's reduce-motion preference.
    #[default]
    System,
    Reduce,
    Full,
}

impl MotionSetting {
    pub const ALL: [MotionSetting; 3] = [
        MotionSetting::System,
        MotionSetting::Reduce,
        MotionSetting::Full,
    ];

    pub fn id(self) -> &'static str {
        match self {
            MotionSetting::System => "system",
            MotionSetting::Reduce => "reduce",
            MotionSetting::Full => "full",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MotionSetting::System => "Match system",
            MotionSetting::Reduce => "Reduce",
            MotionSetting::Full => "Full",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Whether to reduce motion, given the OS preference.
    pub fn reduce(self, os_reduce: bool) -> bool {
        match self {
            MotionSetting::System => os_reduce,
            MotionSetting::Reduce => true,
            MotionSetting::Full => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: ThemeSetting,
    pub motion: MotionSetting,
    /// Interface text size in logical pixels; scales the whole UI.
    pub ui_font_size: f32,
}

pub const DEFAULT_UI_FONT_SIZE: f32 = 13.0;
pub const MIN_UI_FONT_SIZE: f32 = 11.0;
pub const MAX_UI_FONT_SIZE: f32 = 20.0;

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::Dark,
            motion: MotionSetting::System,
            ui_font_size: DEFAULT_UI_FONT_SIZE,
        }
    }
}

/// Settings-level additions to the probe classifier thresholds ([`ClassifierSettings`], ADR-0015).
impl ClassifierSettings {
    /// A hash of every field that affects classification, stable across releases and platforms (FNV-1a over a
    /// canonical text form). Stored per file at classification time; a different hash on rescan means the file
    /// is re-classified from its stored probe fields, without reading its contents again.
    pub fn stable_hash(&self) -> u64 {
        let mut patterns = self.extra_cache_patterns.clone();
        patterns.sort();
        let canonical = format!(
            "classifier/v1;min_side_px={};min_pixels={};min_video_ms={};min_video_side_px={};cache={}",
            self.min_side_px,
            self.min_pixels,
            self.min_video_duration_ms,
            self.min_video_side_px,
            patterns.join("|")
        );
        fnv1a(canonical.as_bytes())
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scanning {
    pub classifier: ClassifierSettings,
    /// External tool for video poster frames (e.g. `ffmpeg`), ADR-0017. `None`: search `PATH`, else skip.
    pub poster_frame_tool: Option<PathBuf>,
    /// Cap of the 2048 px preview cache in GB (ADR-0016).
    pub preview_cache_gb: f64,
    /// Scan hidden folders (dot-folders) too (ADR-0052: on by default).
    pub include_hidden: bool,
    /// Start scanning a source as soon as it is added ("Scan new sources right away", on by default). Off: an added
    /// source waits, "Not scanned yet", until the user starts it from Sources. The CLI's `sources add` never scans.
    pub scan_new_sources: bool,
}

impl Default for Scanning {
    fn default() -> Self {
        Self {
            classifier: ClassifierSettings::default(),
            poster_frame_tool: None,
            preview_cache_gb: 4.0,
            include_hidden: true,
            scan_new_sources: true,
        }
    }
}

/// LLM providers (ADR-0020).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    /// Local LM Studio (OpenAI-compatible), the default: nothing leaves the machine.
    #[default]
    LmStudio,
    /// Any other local OpenAI-compatible server (Ollama, llama.cpp, vLLM).
    OpenAiCompatible,
    OpenAi,
    Anthropic,
    Gemini,
}

impl ProviderId {
    pub const ALL: [ProviderId; 5] = [
        ProviderId::LmStudio,
        ProviderId::OpenAiCompatible,
        ProviderId::OpenAi,
        ProviderId::Anthropic,
        ProviderId::Gemini,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ProviderId::LmStudio => "lm_studio",
            ProviderId::OpenAiCompatible => "openai_compatible",
            ProviderId::OpenAi => "openai",
            ProviderId::Anthropic => "anthropic",
            ProviderId::Gemini => "gemini",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ProviderId::LmStudio => "LM Studio (local)",
            ProviderId::OpenAiCompatible => "OpenAI-compatible (local)",
            ProviderId::OpenAi => "OpenAI",
            ProviderId::Anthropic => "Anthropic",
            ProviderId::Gemini => "Google Gemini",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Hosted providers send previews off the machine and need explicit consent (ADR-0021).
    pub fn is_hosted(self) -> bool {
        matches!(
            self,
            ProviderId::OpenAi | ProviderId::Anthropic | ProviderId::Gemini
        )
    }

    /// The default endpoint for the provider.
    pub fn default_base_url(self) -> &'static str {
        match self {
            ProviderId::LmStudio => "http://localhost:1234/v1",
            ProviderId::OpenAiCompatible => "http://localhost:11434/v1",
            ProviderId::OpenAi => "https://api.openai.com/v1",
            ProviderId::Anthropic => "https://api.anthropic.com/v1",
            ProviderId::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    pub provider: ProviderId,
    pub base_url: String,
    /// Model id; empty means "the server's loaded model".
    pub model: String,
    pub max_concurrent_requests: u32,
    /// Requests per minute; `None` means the provider default ([`Ai::effective_requests_per_minute`]:
    /// unlimited for local providers, [`HOSTED_DEFAULT_REQUESTS_PER_MINUTE`] for hosted ones).
    pub requests_per_minute: Option<u32>,
    /// Seconds one description request may take; `None` means the provider default
    /// ([`Ai::effective_request_timeout_s`]: 300 s local, 120 s hosted). Slow local vision models need long.
    pub request_timeout_s: Option<u32>,
    /// Keychain account name per provider (the key itself lives in the OS keychain, ADR-0031).
    pub key_accounts: Vec<KeyAccount>,
    /// The user's consent to upload previews, given to one provider at one host (ADR-0021, ADR-0047). It covers
    /// only that destination: another provider or server address needs consent again. `None` by default.
    pub consent: Option<HostedConsent>,
}

/// Consent to send previews to one hosted destination: the provider and the normalized destination it was
/// given for (ADR-0047, ADR-0048): `host[:port]` for HTTPS, `scheme://host[:port]` otherwise, lower case, the
/// port only when not the scheme's default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedConsent {
    pub provider: ProviderId,
    pub host: String,
}

/// Default request timeouts in seconds (mirrors `ps_llm`'s defaults).
pub const LOCAL_REQUEST_TIMEOUT_S: u32 = 300;
pub const HOSTED_REQUEST_TIMEOUT_S: u32 = 120;

/// Default requests per minute for hosted providers (spec `ai-queue` "Concurrency and rate limits").
pub const HOSTED_DEFAULT_REQUESTS_PER_MINUTE: u32 = 30;

impl Ai {
    /// The request timeout in effect: the configured one, else 300 s for local and 120 s for hosted providers.
    pub fn effective_request_timeout_s(&self) -> u32 {
        self.request_timeout_s
            .filter(|s| *s > 0)
            .unwrap_or(if self.provider.is_hosted() {
                HOSTED_REQUEST_TIMEOUT_S
            } else {
                LOCAL_REQUEST_TIMEOUT_S
            })
    }

    /// The rate limit in effect: the configured one, else unlimited (`None`) for local providers and
    /// [`HOSTED_DEFAULT_REQUESTS_PER_MINUTE`] for hosted ones.
    pub fn effective_requests_per_minute(&self) -> Option<u32> {
        self.requests_per_minute.or(self
            .provider
            .is_hosted()
            .then_some(HOSTED_DEFAULT_REQUESTS_PER_MINUTE))
    }
}

/// Where a provider's API key is stored: an account name in the OS keychain, never the key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyAccount {
    pub provider: ProviderId,
    pub account: String,
}

impl Default for Ai {
    fn default() -> Self {
        Self {
            provider: ProviderId::LmStudio,
            base_url: ProviderId::LmStudio.default_base_url().to_owned(),
            model: String::new(),
            max_concurrent_requests: 2,
            requests_per_minute: None,
            request_timeout_s: None,
            key_accounts: Vec::new(),
            consent: None,
        }
    }
}

/// Export target profiles (ADR-0022).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportProfile {
    #[default]
    Apple,
    Google,
    Lightroom,
}

impl ExportProfile {
    pub const ALL: [ExportProfile; 3] = [
        ExportProfile::Apple,
        ExportProfile::Google,
        ExportProfile::Lightroom,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ExportProfile::Apple => "apple",
            ExportProfile::Google => "google",
            ExportProfile::Lightroom => "lightroom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ExportProfile::Apple => "Apple Photos",
            ExportProfile::Google => "Google Photos",
            ExportProfile::Lightroom => "Lightroom",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Export {
    pub profile: ExportProfile,
    /// The last library folder exported to.
    pub library: Option<PathBuf>,
    /// Write XMP sidecars with tags and descriptions.
    pub sidecars: bool,
}

impl Default for Export {
    fn default() -> Self {
        Self {
            profile: ExportProfile::Apple,
            library: None,
            sidecars: true,
        }
    }
}

/// Whether PhotoSquirrel checks for and installs updates (ADR-0124, spec `app-updates`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMode {
    /// The user has not answered the update question: nothing is ever sent.
    #[default]
    Undecided,
    /// Check daily, download in the background, install on quit.
    Automatic,
    /// Check daily and say so; download and install only when asked.
    Notify,
    /// Never check on its own ("Check for updates" still works).
    Off,
}

impl UpdateMode {
    pub const CHOICES: [UpdateMode; 3] =
        [UpdateMode::Automatic, UpdateMode::Notify, UpdateMode::Off];

    pub fn id(self) -> &'static str {
        match self {
            UpdateMode::Undecided => "undecided",
            UpdateMode::Automatic => "automatic",
            UpdateMode::Notify => "notify",
            UpdateMode::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UpdateMode::Undecided => "Not chosen yet",
            UpdateMode::Automatic => "Automatic",
            UpdateMode::Notify => "Tell me",
            UpdateMode::Off => "Off",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [
            UpdateMode::Undecided,
            UpdateMode::Automatic,
            UpdateMode::Notify,
            UpdateMode::Off,
        ]
        .into_iter()
        .find(|m| m.id() == id)
    }

    /// Whether scheduled checks run (a manual "Check for updates" always may).
    pub fn checks(self) -> bool {
        matches!(self, UpdateMode::Automatic | UpdateMode::Notify)
    }
}

/// Which releases an installation is offered (ADR-0131, spec `app-updates` "Update channels").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    /// Releases as they reach everyone, on the rollout schedule.
    #[default]
    Stable,
    /// Early versions: dark deploys and release candidates, at once.
    Beta,
}

impl UpdateChannel {
    pub const CHOICES: [UpdateChannel; 2] = [UpdateChannel::Stable, UpdateChannel::Beta];

    pub fn id(self) -> &'static str {
        match self {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Beta => "beta",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UpdateChannel::Stable => "Stable",
            UpdateChannel::Beta => "Beta",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::CHOICES.into_iter().find(|c| c.id() == id)
    }
}

/// `[updates]`. The mode is read leniently: an unknown value fails validation for that key alone and behaves as
/// undecided, so one bad value does not send the whole file to corrupt-file recovery.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Updates {
    pub mode: UpdateMode,
    /// How often the one-time update banner was closed without an answer (after 3, the mode becomes off).
    pub prompt_dismissals: u32,
    /// The update channel; stable unless the user chose beta. Not a mode: changing it never causes a check.
    pub channel: UpdateChannel,
    /// The unknown mode the file named, if any (never written back).
    #[serde(skip)]
    pub invalid_mode: Option<String>,
    /// The unknown channel the file named, if any (never written back).
    #[serde(skip)]
    pub invalid_channel: Option<String>,
}

impl Updates {
    /// Choose a mode; an unknown mode read from the file is forgotten.
    pub fn set_mode(&mut self, mode: UpdateMode) {
        self.mode = mode;
        self.invalid_mode = None;
    }

    /// Choose a channel; an unknown channel read from the file is forgotten.
    pub fn set_channel(&mut self, channel: UpdateChannel) {
        self.channel = channel;
        self.invalid_channel = None;
    }
}

impl<'de> Deserialize<'de> for Updates {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Raw {
            mode: Option<String>,
            prompt_dismissals: u32,
            channel: Option<String>,
        }
        let raw = Raw::deserialize(d)?;
        let (channel, invalid_channel) = match raw
            .channel
            .as_deref()
            .map(|c| (c, UpdateChannel::from_id(c)))
        {
            None => (UpdateChannel::Stable, None),
            Some((_, Some(channel))) => (channel, None),
            Some((other, None)) => (UpdateChannel::Stable, Some(other.to_owned())),
        };
        let (mode, invalid_mode) = match raw.mode.as_deref().map(|m| (m, UpdateMode::from_id(m))) {
            None => (UpdateMode::Undecided, None),
            Some((_, Some(mode))) => (mode, None),
            Some((other, None)) => (UpdateMode::Undecided, Some(other.to_owned())),
        };
        Ok(Self {
            mode,
            prompt_dismissals: raw.prompt_dismissals,
            channel,
            invalid_mode,
            invalid_channel,
        })
    }
}

/// Whether anonymous health reports are recorded and sent (ADR-0130, spec `telemetry`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthReports {
    /// Not asked yet: nothing is recorded or sent.
    #[default]
    Undecided,
    On,
    Off,
}

impl HealthReports {
    pub fn id(self) -> &'static str {
        match self {
            HealthReports::Undecided => "undecided",
            HealthReports::On => "on",
            HealthReports::Off => "off",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        [
            HealthReports::Undecided,
            HealthReports::On,
            HealthReports::Off,
        ]
        .into_iter()
        .find(|c| c.id() == id)
    }
}

/// Whether crash reports are sent (ADR-0130, ADR-0138). Independent of [`HealthReports`] and of the update mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashReports {
    #[default]
    Off,
    /// Each report is shown in full at the next start and sent only when the user says so.
    Ask,
    Always,
}

impl CrashReports {
    pub const CHOICES: [CrashReports; 3] =
        [CrashReports::Off, CrashReports::Ask, CrashReports::Always];

    pub fn id(self) -> &'static str {
        match self {
            CrashReports::Off => "off",
            CrashReports::Ask => "ask",
            CrashReports::Always => "always",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CrashReports::Off => "Off",
            CrashReports::Ask => "Ask me each time",
            CrashReports::Always => "Always send",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::CHOICES.into_iter().find(|c| c.id() == id)
    }
}

/// `[telemetry]`, read leniently like `[updates]`: an unknown value fails validation for that key alone and
/// behaves as off (undecided counts as off too: nothing is recorded or sent).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Telemetry {
    pub health_reports: HealthReports,
    pub crash_reports: CrashReports,
    /// The collector address the user's "on" (or crash "ask"/"always") was given for, empty when none. A choice
    /// counts only while the build's address is this one: a later version that sets or changes the address asks
    /// again, and a file with "on" and no address recorded was never an answer about a real address.
    pub consent_endpoint: String,
    /// The unknown value the file named for `health_reports`, if any (never written back).
    #[serde(skip)]
    pub invalid_health: Option<String>,
    /// The unknown value the file named for `crash_reports`, if any (never written back).
    #[serde(skip)]
    pub invalid_crash: Option<String>,
}

impl Telemetry {
    pub fn set_health(&mut self, choice: HealthReports) {
        self.health_reports = choice;
        self.invalid_health = None;
    }

    pub fn set_crash(&mut self, choice: CrashReports) {
        self.crash_reports = choice;
        self.invalid_crash = None;
    }

    /// Choose for the address `endpoint` (this build's collector address, empty when it has none). Choices given
    /// for another address are withdrawn first ("on" becomes undecided, crash "ask"/"always" off): one saved
    /// address covers both, so answering one question must not revive the other's old answer.
    pub fn set_health_for(&mut self, choice: HealthReports, endpoint: &str) {
        self.rebase(endpoint);
        self.set_health(choice);
    }

    /// As [`Telemetry::set_health_for`], for crash reports.
    pub fn set_crash_for(&mut self, choice: CrashReports, endpoint: &str) {
        self.rebase(endpoint);
        self.set_crash(choice);
    }

    fn rebase(&mut self, endpoint: &str) {
        if self.consent_endpoint == endpoint {
            return;
        }
        if self.health_reports == HealthReports::On {
            self.set_health(HealthReports::Undecided);
        }
        if self.crash_reports != CrashReports::Off {
            self.set_crash(CrashReports::Off);
        }
        self.consent_endpoint = endpoint.to_owned();
    }
}

impl<'de> Deserialize<'de> for Telemetry {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Raw {
            health_reports: Option<String>,
            crash_reports: Option<String>,
            consent_endpoint: Option<String>,
        }
        let raw = Raw::deserialize(d)?;
        let (health_reports, invalid_health) = match raw.health_reports.as_deref() {
            None => (HealthReports::Undecided, None),
            Some(v) => match HealthReports::from_id(v) {
                Some(c) => (c, None),
                // Unknown: off, so nothing is recorded or sent.
                None => (HealthReports::Off, Some(v.to_owned())),
            },
        };
        let (crash_reports, invalid_crash) = match raw.crash_reports.as_deref() {
            None => (CrashReports::Off, None),
            Some(v) => match CrashReports::from_id(v) {
                Some(c) => (c, None),
                None => (CrashReports::Off, Some(v.to_owned())),
            },
        };
        Ok(Self {
            health_reports,
            crash_reports,
            consent_endpoint: raw.consent_endpoint.unwrap_or_default(),
            invalid_health,
            invalid_crash,
        })
    }
}

/// `[review]`: how aggressively similar shots are stacked (best-of-stacks, ADR-0135). Read leniently, like
/// `[updates]`: a window out of range or an unknown similarity fails validation for that key alone and behaves as
/// its default, so one bad value does not send the whole file to corrupt-file recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Review {
    /// Largest capture-time difference of two stacked shots, whole seconds (1-60).
    pub stack_window_s: u32,
    pub stack_similarity: crate::StackSimilarity,
    /// The out-of-range window the file named, if any (never written back).
    #[serde(skip)]
    pub invalid_window: Option<i64>,
    /// The unknown similarity the file named, if any (never written back).
    #[serde(skip)]
    pub invalid_similarity: Option<String>,
}

impl Default for Review {
    fn default() -> Self {
        let t = crate::StackThresholds::default();
        Review {
            stack_window_s: t.window_s,
            stack_similarity: t.similarity,
            invalid_window: None,
            invalid_similarity: None,
        }
    }
}

impl Review {
    /// The thresholds stacks use: the window clamped to its bounds.
    pub fn thresholds(&self) -> crate::StackThresholds {
        crate::StackThresholds {
            window_s: self
                .stack_window_s
                .clamp(crate::MIN_WINDOW_S, crate::MAX_WINDOW_S),
            similarity: self.stack_similarity,
        }
    }

    /// Choose the thresholds; values read from the file that were invalid are forgotten.
    pub fn set_thresholds(&mut self, t: crate::StackThresholds) {
        self.stack_window_s = t.window_s.clamp(crate::MIN_WINDOW_S, crate::MAX_WINDOW_S);
        self.stack_similarity = t.similarity;
        self.invalid_window = None;
        self.invalid_similarity = None;
    }
}

impl<'de> Deserialize<'de> for Review {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Raw {
            stack_window_s: Option<i64>,
            stack_similarity: Option<String>,
        }
        let raw = Raw::deserialize(d)?;
        let mut out = Review::default();
        match raw.stack_window_s {
            Some(w)
                if (i64::from(crate::MIN_WINDOW_S)..=i64::from(crate::MAX_WINDOW_S))
                    .contains(&w) =>
            {
                out.stack_window_s = w as u32;
            }
            Some(w) => out.invalid_window = Some(w),
            None => {}
        }
        if let Some(k) = raw.stack_similarity.as_deref() {
            match crate::StackSimilarity::from_key(k) {
                Some(x) => out.stack_similarity = x,
                None => out.invalid_similarity = Some(k.to_owned()),
            }
        }
        Ok(out)
    }
}

/// One invalid value: the setting's key (dotted path, e.g. `scanning.preview_cache_gb`) and a message for the
/// user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub key: &'static str,
    pub message: String,
}

impl Settings {
    /// Pure checks (ranges, formats). File-system checks such as "the poster-frame tool is executable" are
    /// done by `ps-service::settings`.
    pub fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let mut err = |key: &'static str, message: String| errors.push(FieldError { key, message });
        let gb = self.scanning.preview_cache_gb;
        if !gb.is_finite() || gb <= 0.0 {
            err(
                "scanning.preview_cache_gb",
                "The preview cache must be larger than 0 GB.".into(),
            );
        } else if gb > 4096.0 {
            err(
                "scanning.preview_cache_gb",
                "The preview cache can be at most 4096 GB.".into(),
            );
        }
        let c = &self.scanning.classifier;
        if c.min_side_px == 0 || c.min_side_px > 10_000 {
            err(
                "scanning.classifier.min_side_px",
                "Minimum side must be between 1 and 10,000 px.".into(),
            );
        }
        if c.min_pixels > 100_000_000 {
            err(
                "scanning.classifier.min_pixels",
                "Minimum pixels can be at most 100 megapixels.".into(),
            );
        }
        if c.min_video_duration_ms > 3_600_000 {
            err(
                "scanning.classifier.min_video_duration_ms",
                "Minimum video length must be between 0 and 3600 s.".into(),
            );
        }
        let f = self.appearance.ui_font_size;
        if !f.is_finite() || !(MIN_UI_FONT_SIZE..=MAX_UI_FONT_SIZE).contains(&f) {
            err(
                "appearance.ui_font_size",
                format!("Text size must be between {MIN_UI_FONT_SIZE} and {MAX_UI_FONT_SIZE} px."),
            );
        }
        let url = self.ai.base_url.trim().to_ascii_lowercase();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            err(
                "ai.base_url",
                "The server address must start with http:// or https://.".into(),
            );
        } else if self.ai.provider.is_hosted() && !url.starts_with("https://") {
            // ADR-0048: previews and the API key must never travel unencrypted to a hosted provider.
            err(
                "ai.base_url",
                format!(
                    "{} needs an https:// address: photos and your API key would otherwise be sent unencrypted.",
                    self.ai.provider.label()
                ),
            );
        }
        if self.ai.max_concurrent_requests == 0 || self.ai.max_concurrent_requests > 64 {
            err(
                "ai.max_concurrent_requests",
                "Concurrent requests must be between 1 and 64.".into(),
            );
        }
        if self
            .ai
            .request_timeout_s
            .is_some_and(|s| !(10..=3_600).contains(&s))
        {
            err(
                "ai.request_timeout_s",
                "The request timeout must be between 10 and 3600 seconds.".into(),
            );
        }
        if let Some(w) = self.review.invalid_window {
            err(
                "review.stack_window_s",
                format!(
                    "The stack window must be between {} and {} s, not {w}.",
                    crate::MIN_WINDOW_S,
                    crate::MAX_WINDOW_S
                ),
            );
        } else if !(crate::MIN_WINDOW_S..=crate::MAX_WINDOW_S).contains(&self.review.stack_window_s)
        {
            err(
                "review.stack_window_s",
                format!(
                    "The stack window must be between {} and {} s.",
                    crate::MIN_WINDOW_S,
                    crate::MAX_WINDOW_S
                ),
            );
        }
        if let Some(k) = &self.review.invalid_similarity {
            err(
                "review.stack_similarity",
                format!("Similarity must be strict, balanced or loose, not \"{k}\"."),
            );
        }
        if let Some(mode) = &self.updates.invalid_mode {
            err(
                "updates.mode",
                format!("Unknown update mode {mode:?}: use automatic, notify or off."),
            );
        }
        if let Some(channel) = &self.updates.invalid_channel {
            err(
                "updates.channel",
                format!("Unknown update channel {channel:?}: use stable or beta."),
            );
        }
        if let Some(v) = &self.telemetry.invalid_health {
            err(
                "telemetry.health_reports",
                format!("Unknown value {v:?}: use undecided, on or off."),
            );
        }
        if let Some(v) = &self.telemetry.invalid_crash {
            err(
                "telemetry.crash_reports",
                format!("Unknown value {v:?}: use off, ask or always."),
            );
        }
        if self.ai.requests_per_minute == Some(0) {
            err(
                "ai.requests_per_minute",
                "Requests per minute must be at least 1 (leave it empty for the provider default)."
                    .into(),
            );
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_defaults_follow_the_spec() {
        // Spec ai-queue "Concurrency and rate limits": unlimited for local, 30/min for hosted providers.
        let mut ai = Ai::default();
        assert_eq!(ai.requests_per_minute, None);
        assert_eq!(ai.effective_requests_per_minute(), None);
        ai.provider = ProviderId::OpenAiCompatible;
        assert_eq!(ai.effective_requests_per_minute(), None);
        for p in [
            ProviderId::OpenAi,
            ProviderId::Anthropic,
            ProviderId::Gemini,
        ] {
            ai.provider = p;
            assert_eq!(ai.effective_requests_per_minute(), Some(30));
        }
        ai.requests_per_minute = Some(12);
        assert_eq!(ai.effective_requests_per_minute(), Some(12));
        let mut s = Settings::default();
        s.ai.requests_per_minute = Some(0);
        assert!(
            s.validate()
                .iter()
                .any(|e| e.key == "ai.requests_per_minute")
        );
    }

    #[test]
    fn defaults_follow_the_adrs() {
        let s = Settings::default();
        assert_eq!(s.settings_version, SETTINGS_VERSION);
        assert_eq!(s.appearance.theme, ThemeSetting::Dark);
        assert_eq!(s.ai.provider, ProviderId::LmStudio);
        assert_eq!(s.ai.base_url, "http://localhost:1234/v1");
        assert!(s.ai.consent.is_none());
        let c = &s.scanning.classifier;
        assert_eq!((c.min_side_px, c.min_pixels), (200, 120_000));
        assert_eq!(c.min_video_duration_ms, 2_000);
        assert_eq!(s.scanning.preview_cache_gb, 4.0);
        assert!(s.validate().is_empty(), "{:?}", s.validate());
    }

    #[test]
    fn classifier_hash_is_stable_and_sensitive() {
        let a = ClassifierSettings::default();
        assert_eq!(a.stable_hash(), ClassifierSettings::default().stable_hash());
        let mut b = a.clone();
        b.min_side_px = 100;
        assert_ne!(a.stable_hash(), b.stable_hash());
        let mut c = a.clone();
        c.extra_cache_patterns = vec!["b".into(), "a".into()];
        let mut d = a.clone();
        d.extra_cache_patterns = vec!["a".into(), "b".into()];
        assert_eq!(c.stable_hash(), d.stable_hash(), "order-insensitive");
    }

    #[test]
    fn validation_rejects_bad_values() {
        let mut s = Settings::default();
        s.scanning.preview_cache_gb = -1.0;
        s.ai.base_url = "localhost".into();
        let keys: Vec<_> = s.validate().into_iter().map(|e| e.key).collect();
        assert_eq!(keys, vec!["scanning.preview_cache_gb", "ai.base_url"]);
    }

    #[test]
    fn ids_round_trip() {
        for t in ThemeSetting::ALL {
            assert_eq!(ThemeSetting::from_id(t.id()), Some(t));
        }
        for m in MotionSetting::ALL {
            assert_eq!(MotionSetting::from_id(m.id()), Some(m));
        }
        for p in ProviderId::ALL {
            assert_eq!(ProviderId::from_id(p.id()), Some(p));
        }
        for p in ExportProfile::ALL {
            assert_eq!(ExportProfile::from_id(p.id()), Some(p));
        }
    }
}
