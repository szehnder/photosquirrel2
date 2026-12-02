//! Opt-in anonymous reports for the app (spec `telemetry`; ADR-0130, ADR-0137, ADR-0138).
//!
//! [`TelemetryService`] decides whether anything may be recorded or sent, records the fixed events from the
//! typed outcomes the update service already has, and sends one small report a day. **Nothing is recorded, queued
//! or requested** unless all of these hold: this is the release desktop app, the user chose "on", no environment
//! override says off, and the build has a collector address ([`ps_telemetry::BUILT_IN_ENDPOINT`], empty in this
//! version). Every call that touches a file or the network belongs on a background thread; the UI reads
//! [`Snapshot`]s made there.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use ps_model::settings::{CrashReports, HealthReports, UpdateMode};
use ps_telemetry::crash;
use ps_telemetry::schema::{
    self, CheckResult, Day, DownloadResult, Event, InstallResult, Reason, Report, UpdateModeId,
    Version,
};
use ps_telemetry::send::{Endpoint, Http, Transport};
pub use ps_telemetry::store::SENT_KEPT;
use ps_telemetry::store::{self, Sent, TelemetryDir};
use ps_update::UpdateState;
use ps_update::state::FailureReason;

use crate::updates::{CheckOutcome, Installation, Kind, Observation, UpdateDir};

/// No request before this many seconds after start ("Quiet start").
pub const FIRST_SEND_AFTER_S: i64 = 60;
/// Sends are at least a day apart, plus the jitter drawn at the last attempt.
pub const SEND_INTERVAL_S: i64 = 24 * 60 * 60;

/// Why reports can or cannot happen in this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// Reports may be recorded and sent when the user chose "on".
    Ready,
    /// This version has no collector address yet: nothing is recorded or sent whatever the user chose.
    NoAddress,
    /// An environment variable forces reports off (its name).
    ForcedOff(&'static str),
    /// A developer build: never reports.
    DeveloperBuild,
}

/// Everything the service needs from its surroundings; tests build their own.
pub struct Config {
    pub release_build: bool,
    pub system: Option<ps_telemetry::schema::System>,
    pub endpoint: Option<Endpoint>,
    pub forced_off: Option<&'static str>,
    pub dir: Option<TelemetryDir>,
    pub update_dir: Option<UpdateDir>,
    pub installation: Option<Installation>,
    pub transport: Arc<dyn Transport>,
    pub app_version: String,
    pub started_at: i64,
}

impl Config {
    /// The configuration of this process: the real folder, address, system and transport.
    pub fn this_build(
        installation: Installation,
        update_dir: Option<UpdateDir>,
        started_at: i64,
    ) -> Self {
        let release_build = ps_update::build::RELEASE_BUILD;
        let endpoint = Endpoint::this_build(release_build);
        // A developer build has no installation kind. With the loopback test override set (screenshots, local
        // trials; nothing listens there unless the developer runs it) it reports as an archive, so the interface can
        // be seen; it still reaches the loopback address only.
        let kind = map_kind(installation.kind)
            .or_else(|| endpoint.as_ref().map(|_| schema::Kind::Archive));
        Self {
            release_build,
            system: kind.map(ps_telemetry::system::probe),
            endpoint,
            forced_off: ps_telemetry::system::forced_off(),
            dir: TelemetryDir::for_user(release_build),
            update_dir,
            installation: Some(installation),
            transport: Arc::new(Http::new()),
            app_version: ps_update::build::current_version().to_string(),
            started_at,
        }
    }
}

fn map_kind(kind: Kind) -> Option<schema::Kind> {
    Some(match kind {
        Kind::AppImage => schema::Kind::Appimage,
        Kind::MacApp => schema::Kind::MacApp,
        Kind::WindowsSetup => schema::Kind::WindowsSetup,
        Kind::Deb => schema::Kind::Deb,
        Kind::Archive => schema::Kind::Archive,
        Kind::Developer => return None,
    })
}

fn map_reason(class: ps_update::ReasonClass) -> Reason {
    use ps_update::ReasonClass as C;
    match class {
        C::Network => Reason::Network,
        C::HttpStatus => Reason::HttpStatus,
        C::UntrustedRedirect => Reason::UntrustedRedirect,
        C::Signature => Reason::Signature,
        C::HashMismatch => Reason::HashMismatch,
        C::NoSpace => Reason::NoSpace,
        C::OsRefused => Reason::OsRefused,
        C::VersionCheck => Reason::VersionCheck,
        C::StartFailed => Reason::StartFailed,
        C::User => Reason::User,
        C::Io => Reason::Io,
        C::Other => Reason::Other,
    }
}

fn map_mode(mode: UpdateMode) -> UpdateModeId {
    match mode {
        UpdateMode::Undecided => UpdateModeId::Undecided,
        UpdateMode::Automatic => UpdateModeId::Automatic,
        UpdateMode::Notify => UpdateModeId::Notify,
        UpdateMode::Off => UpdateModeId::Off,
    }
}

/// What the UI shows, read on a background thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub availability: Availability,
    pub health: HealthReports,
    pub crash: CrashReports,
    /// The exact text of the report that would go out now, when events wait.
    pub waiting: Option<String>,
    pub waiting_events: usize,
    /// The last reports sent, newest first.
    pub sent: Vec<Sent>,
    /// An example report from this installation's real system values, marked as not sent by the UI.
    pub example: String,
    /// The collector told this version to stop.
    pub stopped: bool,
    /// The address reports go to, for the view (`None` while unset).
    pub address: Option<String>,
    /// The oldest stored crash report waiting for the user's answer (crash reports on "ask").
    pub pending_crash: Option<String>,
}

/// What a request's answer means for what was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Accepted (`2xx`).
    Sent,
    /// Refused for good (`4xx` other than `408` and `429`): dropped, not retried.
    Dropped,
    /// The collector told this version to stop (`410`).
    Stop,
    /// A failure that may pass: try again after the next interval.
    Retry,
}

struct Shared {
    cfg: Config,
    health: AtomicU8,
    crash: AtomicU8,
    /// Serializes work on the telemetry folder.
    files: Mutex<()>,
}

/// The app's telemetry service. Cheap to clone.
#[derive(Clone)]
pub struct TelemetryService {
    shared: Arc<Shared>,
}

fn health_code(c: HealthReports) -> u8 {
    match c {
        HealthReports::Undecided => 0,
        HealthReports::On => 1,
        HealthReports::Off => 2,
    }
}

fn crash_code(c: CrashReports) -> u8 {
    match c {
        CrashReports::Off => 0,
        CrashReports::Ask => 1,
        CrashReports::Always => 2,
    }
}

impl TelemetryService {
    /// A service. The user's choices start undecided and off until [`TelemetryService::set_choices`].
    pub fn new(cfg: Config) -> Self {
        Self {
            shared: Arc::new(Shared {
                cfg,
                health: AtomicU8::new(0),
                crash: AtomicU8::new(0),
                files: Mutex::new(()),
            }),
        }
    }

    pub fn availability(&self) -> Availability {
        let c = &self.shared.cfg;
        if !c.release_build && c.endpoint.is_none() {
            return Availability::DeveloperBuild;
        }
        if let Some(var) = c.forced_off {
            return Availability::ForcedOff(var);
        }
        if c.endpoint.is_none() || c.system.is_none() || c.dir.is_none() {
            return if c.release_build {
                Availability::NoAddress
            } else {
                Availability::DeveloperBuild
            };
        }
        Availability::Ready
    }

    pub fn health(&self) -> HealthReports {
        match self.shared.health.load(Ordering::SeqCst) {
            1 => HealthReports::On,
            2 => HealthReports::Off,
            _ => HealthReports::Undecided,
        }
    }

    pub fn crash(&self) -> CrashReports {
        match self.shared.crash.load(Ordering::SeqCst) {
            1 => CrashReports::Ask,
            2 => CrashReports::Always,
            _ => CrashReports::Off,
        }
    }

    /// Whether events are recorded and sent right now.
    pub fn recording(&self) -> bool {
        self.availability() == Availability::Ready && self.health() == HealthReports::On
    }

    fn crash_active(&self) -> bool {
        self.availability() == Availability::Ready && self.crash() != CrashReports::Off
    }

    /// The address a choice made now is a choice about: this build's collector address, empty when it has none.
    /// A saved choice carries it (`telemetry.consent_endpoint`) and counts only while it is still this one.
    pub fn consent_address(&self) -> String {
        self.shared
            .cfg
            .endpoint
            .as_ref()
            .map(|e| e.base().to_owned())
            .unwrap_or_default()
    }

    /// What the saved choices mean in this build: "on" and crash "ask"/"always" count only when they were given
    /// for the address this build has (and it has one); otherwise they are undecided and off. "Off" always stands.
    pub fn effective(
        &self,
        health: HealthReports,
        crash_choice: CrashReports,
        consent_endpoint: &str,
    ) -> (HealthReports, CrashReports) {
        let current = self.consent_address();
        if !current.is_empty() && current == consent_endpoint {
            return (health, crash_choice);
        }
        (
            match health {
                HealthReports::On => HealthReports::Undecided,
                other => other,
            },
            CrashReports::Off,
        )
    }

    /// The user's choices changed (or were just read), as made for this build's address. Tests and developer
    /// tools use this; the app passes the saved address to [`TelemetryService::set_choices_for`].
    pub fn set_choices(&self, health: HealthReports, crash_choice: CrashReports) {
        self.set_choices_for(health, crash_choice, &self.consent_address());
    }

    /// The saved choices and the address they were given for changed (or were just read). Turning health reports
    /// off deletes the queue at once and sends nothing; turning crash reports off deletes stored crash reports
    /// and stops the capture.
    pub fn set_choices_for(
        &self,
        health: HealthReports,
        crash_choice: CrashReports,
        consent_endpoint: &str,
    ) {
        self.set_choices_atomic_for(health, crash_choice, consent_endpoint);
        let _guard = self.lock();
        if let Some(dir) = &self.shared.cfg.dir {
            if !self.recording()
                && dir.queue_file().exists()
                && let Err(e) = store::purge_queue(dir)
            {
                log::warn!("telemetry queue not removed: {e}");
            }
            if !self.crash_active() && dir.crash_dir().exists() {
                crash::purge(dir);
            }
        }
    }

    /// The choices take effect now, without touching a file (the UI thread may call this); the files that must
    /// go follow in [`TelemetryService::set_choices_for`].
    pub fn set_choices_atomic(&self, health: HealthReports, crash_choice: CrashReports) {
        self.set_choices_atomic_for(health, crash_choice, &self.consent_address());
    }

    pub fn set_choices_atomic_for(
        &self,
        health: HealthReports,
        crash_choice: CrashReports,
        consent_endpoint: &str,
    ) {
        let (health, crash_choice) = self.effective(health, crash_choice, consent_endpoint);
        self.shared
            .health
            .store(health_code(health), Ordering::SeqCst);
        self.shared
            .crash
            .store(crash_code(crash_choice), Ordering::SeqCst);
        crash::set_enabled(self.crash_active());
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.shared.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn app(&self) -> Option<Version> {
        Version::new(&self.shared.cfg.app_version)
    }

    /// Chain the panic hook for crash reports (release desktop app only; it writes only while crash reports are
    /// on). Call once, early.
    pub fn install_crash_hook(&self) {
        let c = &self.shared.cfg;
        if c.release_build
            && let (Some(dir), Some(system), Some(app)) =
                (c.dir.clone(), c.system.clone(), self.app())
        {
            crash::install_hook(dir, system, app);
        }
    }

    fn today(now: i64) -> Day {
        Day::from_epoch(now)
    }

    /// Record one event (only while reporting is on).
    fn record(&self, event: Event, now: i64) {
        if !self.recording() {
            return;
        }
        let _guard = self.lock();
        if let Some(dir) = &self.shared.cfg.dir
            && let Err(e) = store::append(dir, vec![event], Self::today(now).epoch_days())
        {
            log::warn!("telemetry event not stored: {e}");
        }
    }

    /// The update service finished a check or a download.
    pub fn observe(&self, what: Observation<'_>, now: i64) {
        if !self.recording() {
            return;
        }
        let (Some(app), day) = (self.app(), Self::today(now)) else {
            return;
        };
        let event = match what {
            Observation::Check(Ok(CheckOutcome::UpToDate)) => Event::UpdateCheck {
                day,
                app,
                result: CheckResult::UpToDate,
                reason: None,
            },
            Observation::Check(Ok(CheckOutcome::Available)) => Event::UpdateCheck {
                day,
                app,
                result: CheckResult::Available,
                reason: None,
            },
            Observation::Check(Err(class)) => Event::UpdateCheck {
                day,
                app,
                result: CheckResult::Failed,
                reason: Some(map_reason(class)),
            },
            Observation::Download { target, result } => {
                let Some(target) = Version::new(target) else {
                    return;
                };
                Event::UpdateDownload {
                    day,
                    app,
                    target,
                    result: if result.is_ok() {
                        DownloadResult::Ok
                    } else {
                        DownloadResult::Failed
                    },
                    reason: result.err().map(map_reason),
                }
            }
        };
        self.record(event, now);
    }

    /// Hook this service to the update service's outcomes.
    pub fn follow(&self, updates: &crate::updates::UpdateService) {
        let me = self.clone();
        updates.set_observer(Arc::new(move |what| {
            me.observe(what, ps_update::now_secs());
        }));
    }

    /// The install outcomes of this start that were not recorded yet, with their keys.
    fn install_outcomes(
        &self,
        state: &UpdateState,
        now: i64,
        seen: &store::State,
    ) -> Vec<(String, Event)> {
        let c = &self.shared.cfg;
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let installed = c.app_version.as_str();
        let day = Self::today(now);
        let version = |v: &str| Version::new(v);
        let mut out = Vec::new();
        let mut push = |key: String, event: Option<Event>| {
            if let Some(event) = event {
                out.push((key, event));
            }
        };
        if let Some(t) = state
            .trial
            .as_ref()
            .filter(|t| t.ok && t.version == installed)
        {
            let previous = state.kept.as_ref().and_then(|k| version(&k.version));
            push(
                format!("ok:{}", t.version),
                previous.map(|previous| Event::UpdateInstall {
                    day: day.clone(),
                    app: app.clone(),
                    previous,
                    target: app.clone(),
                    result: InstallResult::Ok,
                    reason: None,
                }),
            );
        }
        if let Some(f) = &state.last_failure {
            let key = format!("fail:{}:{}", f.at, f.version);
            let event = match f.reason {
                // The restored version reports the rollback.
                FailureReason::Start if f.current == installed => {
                    version(&f.version).map(|target| Event::UpdateInstall {
                        day: day.clone(),
                        app: app.clone(),
                        previous: app.clone(),
                        target,
                        result: InstallResult::RolledBack,
                        reason: Some(Reason::StartFailed),
                    })
                }
                // Kept despite failed starts: the version itself reports a failure.
                FailureReason::StartKept if f.version == installed => Some(Event::UpdateInstall {
                    day: day.clone(),
                    app: app.clone(),
                    previous: app.clone(),
                    target: app.clone(),
                    result: InstallResult::Failed,
                    reason: Some(Reason::StartFailed),
                }),
                FailureReason::Install if f.current == installed => {
                    version(&f.version).map(|target| Event::UpdateInstall {
                        day: day.clone(),
                        app: app.clone(),
                        previous: app.clone(),
                        target,
                        result: InstallResult::Failed,
                        reason: Some(map_reason(f.class)),
                    })
                }
                _ => None,
            };
            push(key, event);
        }
        if let Some(r) = state.rolled_back.as_ref().filter(|r| r.to == installed) {
            push(
                format!("user:{}", r.at),
                version(&r.from).map(|target| Event::UpdateInstall {
                    day: day.clone(),
                    app: app.clone(),
                    previous: app.clone(),
                    target,
                    result: InstallResult::RolledBack,
                    reason: Some(Reason::User),
                }),
            );
        }
        // An installation that cannot update itself (a `.deb`, an archive): a newer version than at the last start
        // means the user updated it.
        let by_hand = c.installation.as_ref().is_some_and(|i| !i.can_install());
        if by_hand
            && let Some(previous) = seen.last_seen_version.as_deref()
            && ps_update::version::newer_text(installed, previous)
        {
            push(
                format!("ver:{installed}"),
                version(previous).map(|previous| Event::UpdateInstall {
                    day: day.clone(),
                    app: app.clone(),
                    previous,
                    target: app.clone(),
                    result: InstallResult::Ok,
                    reason: None,
                }),
            );
        }
        out
    }

    /// The first frame was drawn: record `active_day` (once per UTC day) and the install outcomes of this start.
    /// The very first start with reports on marks what already happened as seen and records nothing about it.
    pub fn first_frame(&self, update_mode: UpdateMode, now: i64) {
        if !self.recording() {
            return;
        }
        let (Some(dir), Some(app)) = (self.shared.cfg.dir.clone(), self.app()) else {
            return;
        };
        let _guard = self.lock();
        let mut state = store::load_state(&dir);
        let update_state = self
            .shared
            .cfg
            .update_dir
            .as_ref()
            .map(UpdateState::load)
            .unwrap_or_default();
        let mut events = Vec::new();
        let outcomes = self.install_outcomes(&update_state, now, &state);
        match state.install_keys.as_mut() {
            None => {
                // Opted in just now: nothing about earlier days is recorded.
                state.install_keys = Some(outcomes.into_iter().map(|(k, _)| k).collect());
            }
            Some(keys) => {
                for (key, event) in outcomes {
                    if !keys.contains(&key) {
                        keys.push(key);
                        events.push(event);
                    }
                }
                let extra = keys.len().saturating_sub(8);
                keys.drain(..extra);
            }
        }
        let today = Self::today(now);
        if state.last_active_day.as_deref() != Some(today.as_str()) {
            state.last_active_day = Some(today.as_str().to_owned());
            events.push(Event::ActiveDay {
                day: today.clone(),
                app,
                update_mode: map_mode(update_mode),
            });
        }
        state.last_seen_version = Some(self.shared.cfg.app_version.clone());
        if let Err(e) = store::save_state(&dir, &state) {
            log::warn!("telemetry state not saved: {e}");
        }
        if let Err(e) = store::append(&dir, events, today.epoch_days()) {
            log::warn!("telemetry events not stored: {e}");
        }
    }

    /// Send what is due at `now`: one report, at most once a day, never in the first minute, nothing when the
    /// queue is empty. A failure is silent and waits for the next day; a permanent refusal (`4xx` other than
    /// timeouts and rate limits) drops that batch instead. The files are locked while they are read and written,
    /// never while a request is in flight.
    pub fn tick(&self, now: i64) {
        let c = &self.shared.cfg;
        if now < c.started_at + FIRST_SEND_AFTER_S {
            return;
        }
        let health_on = self.recording();
        let crash_always = self.crash_active() && self.crash() == CrashReports::Always;
        if !health_on && !crash_always {
            return;
        }
        let (Some(dir), Some(endpoint), Some(system)) =
            (c.dir.clone(), c.endpoint.clone(), c.system.clone())
        else {
            return;
        };
        // Phase 1, locked: decide, mark the attempt and take what to send.
        let (queued, body, crashes) = {
            let _guard = self.lock();
            let mut state = store::load_state(&dir);
            let due = state.last_attempt.is_none_or(|at| {
                now >= at + SEND_INTERVAL_S + i64::try_from(state.jitter_s).unwrap_or(0)
            });
            if !due || state.stopped_by.as_deref() == Some(c.app_version.as_str()) {
                return;
            }
            if health_on {
                let _ = store::prune(&dir, Self::today(now).epoch_days());
            }
            let queued = if health_on {
                store::queue(&dir)
            } else {
                Vec::new()
            };
            let crashes = if crash_always {
                crash::expire(&dir, now);
                crash::stored(&dir)
            } else {
                Vec::new()
            };
            if queued.is_empty() && crashes.is_empty() {
                return;
            }
            // The attempt is recorded before the request: a crash or a kill must not cause a second one today.
            state.last_attempt = Some(now);
            state.jitter_s = jitter();
            if let Err(e) = store::save_state(&dir, &state) {
                log::warn!("telemetry state not saved: {e}");
                return;
            }
            let (count, body) = if queued.is_empty() {
                (0, String::new())
            } else {
                fit(&system, &queued)
            };
            (queued[..count].to_vec(), body, crashes)
        };
        if !queued.is_empty() {
            // Phase 2, unlocked: the request.
            let outcome = self.post(&endpoint.report_url(), &body);
            // Phase 3, locked again: what the user did meanwhile wins.
            let _guard = self.lock();
            match outcome {
                Outcome::Sent | Outcome::Dropped => {
                    // Trim only what was sent: the queue may have been emptied (reports turned off) or grown.
                    let now_queue = store::queue(&dir);
                    if now_queue.starts_with(&queued)
                        && let Err(e) = store::remove_sent(&dir, queued.len())
                    {
                        log::warn!("telemetry queue not trimmed: {e}");
                    }
                    if outcome == Outcome::Sent {
                        let _ = store::record_sent(
                            &dir,
                            Sent {
                                day: Self::today(now).as_str().to_owned(),
                                address: endpoint.report_url(),
                                body,
                            },
                        );
                    }
                }
                Outcome::Stop => {
                    let mut state = store::load_state(&dir);
                    state.stopped_by = Some(c.app_version.clone());
                    let _ = store::save_state(&dir, &state);
                    return;
                }
                Outcome::Retry => {}
            }
        }
        for stored in crashes {
            {
                let _guard = self.lock();
                if !self.crash_active() || !stored.path.exists() {
                    break;
                }
                let mut state = store::load_state(&dir);
                if !self.crash_slot(&dir, &mut state, now) {
                    break;
                }
            }
            let outcome = self.post(&endpoint.crash_url(), &stored.text);
            if matches!(outcome, Outcome::Sent | Outcome::Dropped) {
                let _guard = self.lock();
                let _ = std::fs::remove_file(&stored.path);
            }
        }
    }

    /// Whether another crash report may be sent today (five at most), counting it.
    fn crash_slot(&self, dir: &TelemetryDir, state: &mut store::State, now: i64) -> bool {
        let today = Self::today(now);
        if state.crash_day.as_deref() != Some(today.as_str()) {
            state.crash_day = Some(today.as_str().to_owned());
            state.crashes_sent_today = 0;
        }
        if state.crashes_sent_today >= crash::MAX_PER_DAY {
            return false;
        }
        state.crashes_sent_today += 1;
        let _ = store::save_state(dir, state);
        true
    }

    /// One request, no lock held, and what its answer means.
    fn post(&self, url: &str, body: &str) -> Outcome {
        match self.shared.cfg.transport.post(url, body) {
            Ok(status) if (200..300).contains(&status) => Outcome::Sent,
            Ok(410) => Outcome::Stop,
            // A refusal that will not change on a retry (the collector said this exact body is not acceptable):
            // the batch is dropped, not offered again every day for a month.
            Ok(status) if (400..500).contains(&status) && status != 408 && status != 429 => {
                log::debug!("telemetry report refused with {status}; dropped");
                Outcome::Dropped
            }
            Ok(status) => {
                log::debug!("telemetry report answered {status}");
                Outcome::Retry
            }
            Err(e) => {
                log::debug!("telemetry report not sent: {e}");
                Outcome::Retry
            }
        }
    }

    /// The oldest stored crash report, when crash reports are on "ask" and one waits for the user's answer.
    pub fn pending_crash(&self, now: i64) -> Option<crash::Stored> {
        if !self.crash_active() || self.crash() != CrashReports::Ask {
            return None;
        }
        let dir = self.shared.cfg.dir.clone()?;
        let _guard = self.lock();
        crash::expire(&dir, now);
        crash::stored(&dir).into_iter().next()
    }

    /// "Send" on the crash card: exactly the shown text, one request now, whatever the daily slot says.
    /// Returns whether it was sent (the report is then deleted); a failure keeps it for the next start. A permanent
    /// refusal deletes it too (it would never be accepted). No lock is held during the request.
    pub fn send_crash(&self, stored: &crash::Stored, now: i64) -> bool {
        if !self.crash_active() {
            return false;
        }
        let (Some(dir), Some(endpoint)) = (
            self.shared.cfg.dir.clone(),
            self.shared.cfg.endpoint.clone(),
        ) else {
            return false;
        };
        {
            let _guard = self.lock();
            let mut state = store::load_state(&dir);
            if !self.crash_slot(&dir, &mut state, now) {
                return false;
            }
        }
        let outcome = self.post(&endpoint.crash_url(), &stored.text);
        if matches!(outcome, Outcome::Sent | Outcome::Dropped) {
            let _guard = self.lock();
            let _ = std::fs::remove_file(&stored.path);
        }
        outcome == Outcome::Sent
    }

    /// "Don't send": the report is deleted.
    pub fn discard_crash(&self, stored: &crash::Stored) {
        let _guard = self.lock();
        let _ = std::fs::remove_file(&stored.path);
    }

    /// Read everything the UI shows. Touches files: call it off the UI thread.
    pub fn snapshot(&self, update_mode: UpdateMode, now: i64) -> Snapshot {
        let c = &self.shared.cfg;
        let _guard = self.lock();
        let (waiting, waiting_events, sent, stopped) = match (&c.dir, &c.system) {
            (Some(dir), Some(system)) if self.recording() => {
                let queued = store::queue(dir);
                let (count, body) = if queued.is_empty() {
                    (0, String::new())
                } else {
                    fit(system, &queued)
                };
                (
                    (count > 0).then_some(body),
                    queued.len(),
                    store::sent(dir),
                    store::load_state(dir).stopped_by.as_deref() == Some(c.app_version.as_str()),
                )
            }
            (Some(dir), _) if dir.exists() => (None, 0, store::sent(dir), false),
            _ => (None, 0, Vec::new(), false),
        };
        let pending_crash = (self.crash_active() && self.crash() == CrashReports::Ask)
            .then(|| {
                c.dir
                    .as_ref()
                    .and_then(|d| crash::stored(d).into_iter().next())
            })
            .flatten()
            .map(|s| s.text);
        Snapshot {
            availability: self.availability(),
            health: self.health(),
            crash: self.crash(),
            waiting,
            waiting_events,
            sent,
            example: self.example(update_mode, now),
            stopped,
            address: c.endpoint.as_ref().map(|e| e.report_url()),
            pending_crash,
        }
    }

    /// An example report from this installation's real system values: what a day of reporting looks like.
    pub fn example(&self, update_mode: UpdateMode, now: i64) -> String {
        let c = &self.shared.cfg;
        let system = c
            .system
            .clone()
            .unwrap_or_else(|| ps_telemetry::system::probe(schema::Kind::Appimage));
        let (Some(app), day) = (self.app(), Self::today(now)) else {
            return String::new();
        };
        let events = vec![
            Event::ActiveDay {
                day: day.clone(),
                app: app.clone(),
                update_mode: map_mode(update_mode),
            },
            Event::UpdateCheck {
                day,
                app,
                result: CheckResult::UpToDate,
                reason: None,
            },
        ];
        schema::serialize(&Report::new(&system, events))
    }

    /// The reason the Privacy group gives for reports being unavailable, if they are.
    pub fn unavailable_text(&self) -> Option<String> {
        match self.availability() {
            Availability::Ready => None,
            Availability::NoAddress => {
                Some("Reports can't be sent yet in this version, so nothing is recorded.".into())
            }
            Availability::ForcedOff(var) => Some(format!("Switched off by your system ({var})")),
            Availability::DeveloperBuild => Some("Developer builds never send reports.".into()),
        }
    }
}

/// The first events of the queue that make one report within the caps (50 events, 16 KiB), with its text.
fn fit(system: &ps_telemetry::schema::System, queued: &[Event]) -> (usize, String) {
    let mut count = queued.len().min(schema::MAX_EVENTS);
    loop {
        let body = schema::serialize(&Report::new(system, queued[..count].to_vec()));
        if body.len() <= schema::MAX_BYTES || count <= 1 {
            return (count, body);
        }
        count -= 1;
    }
}

/// 0-3600 s from the clock: not secret, never sent.
fn jitter() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::from(d.subsec_nanos()) % 3601)
}

/// The telemetry folder of this user, for tests that point the service elsewhere.
pub use ps_telemetry::store::TelemetryDir as Dir;

/// Test support (headless UI tests and the service's own): a recording transport and a ready configuration.
/// It opens no socket and never names a real host.
pub mod testing {
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use ps_telemetry::schema::{Arch, Distribution, Family, Kind, Os, OsVersion, System};
    use ps_telemetry::send::{Endpoint, SendError, Transport};
    use ps_telemetry::store::TelemetryDir;

    use super::Config;
    use crate::updates::{Installation, Kind as InstallKind, UpdateDir};

    /// Records every `POST` as (url, body) and answers 204.
    #[derive(Default)]
    pub struct Recorder {
        pub posts: Mutex<Vec<(String, String)>>,
    }

    impl Transport for Recorder {
        fn post(&self, url: &str, body: &str) -> Result<u16, SendError> {
            self.posts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((url.to_owned(), body.to_owned()));
            Ok(204)
        }
    }

    /// The reserved test host reports go to in headless tests (it does not exist).
    pub const TEST_HOST: &str = "https://telemetry.example.test";

    /// A release-build configuration under `root`, with an address (`with_address`) or without one.
    pub fn config(
        root: &Path,
        recorder: Arc<Recorder>,
        app_version: &str,
        with_address: bool,
    ) -> Config {
        Config {
            release_build: true,
            system: Some(System {
                os: Os {
                    family: Family::Linux,
                    distribution: Some(Distribution::Ubuntu),
                    version: OsVersion::new("24.04"),
                },
                arch: Arch::X86_64,
                kind: Kind::Appimage,
            }),
            endpoint: with_address.then(|| Endpoint::for_tests(TEST_HOST)),
            forced_off: None,
            dir: Some(TelemetryDir::at(root.join("telemetry"))),
            update_dir: Some(UpdateDir::at(root.join("updates"))),
            installation: Some(Installation {
                kind: InstallKind::AppImage,
                location: root.join("PhotoSquirrel.AppImage"),
                cannot_install: None,
            }),
            transport: recorder,
            app_version: app_version.to_owned(),
            started_at: crate::updates::now_secs(),
        }
    }
    /// Store a sample crash report under `root` (as a panic would) and return its exact text.
    pub fn store_sample_crash(root: &Path, now: i64) -> String {
        use ps_telemetry::crash;
        use ps_telemetry::schema::{Frame, Module, Offset, Version};
        let system = config(root, Arc::default(), "0.5.1", true)
            .system
            .expect("a system");
        let report = crash::build_report(
            &system,
            &Version::new("0.5.1").expect("a version"),
            Some("ps-scan-walk-1"),
            Some(("crates/ps-scan/src/walk.rs", 212, 17)),
            vec![
                Frame {
                    module: Module::Photosquirrel,
                    offset: Offset::new("0x1a2b3c"),
                },
                Frame {
                    module: Module::Other,
                    offset: None,
                },
            ],
        );
        let dir = TelemetryDir::at(root.join("telemetry"));
        let path = crash::store(&dir, &report, now).expect("stored");
        std::fs::read_to_string(path).expect("read back")
    }
}
