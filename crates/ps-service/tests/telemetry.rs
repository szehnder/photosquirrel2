//! Spec `telemetry`: what is recorded, queued and sent, and when (ADR-0130). Everything runs against a recording
//! transport or a loopback server in temp folders; nothing touches the real telemetry host or folder.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use ps_model::settings::{CrashReports, HealthReports, UpdateMode};
use ps_service::telemetry::{Availability, Config, TelemetryService};
use ps_service::updates::{CheckOutcome, Installation, Kind, Observation};
use ps_telemetry::schema::{self, Arch, Distribution, Family, Os, OsVersion, System};
use ps_telemetry::send::{Endpoint, SendError, Transport};
use ps_telemetry::store::{self, TelemetryDir};
use ps_update::UpdateDir;
use ps_update::state::{Failure, FailureReason, Kept, Trial, UpdateState};

const T0: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

struct Rec {
    posts: Mutex<Vec<(String, String)>>,
    status: AtomicU16,
    offline: std::sync::atomic::AtomicBool,
}

impl Transport for Rec {
    fn post(&self, url: &str, body: &str) -> Result<u16, SendError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(SendError::Network("offline".into()));
        }
        self.posts
            .lock()
            .unwrap()
            .push((url.to_owned(), body.to_owned()));
        Ok(self.status.load(Ordering::SeqCst))
    }
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    tdir: TelemetryDir,
    udir: UpdateDir,
    rec: Arc<Rec>,
    svc: TelemetryService,
}

fn system() -> System {
    System {
        os: Os {
            family: Family::Linux,
            distribution: Some(Distribution::Ubuntu),
            version: OsVersion::new("24.04"),
        },
        arch: Arch::X86_64,
        kind: schema::Kind::Appimage,
    }
}

fn appimage(root: &Path) -> Installation {
    Installation {
        kind: Kind::AppImage,
        location: root.join("PhotoSquirrel.AppImage"),
        cannot_install: None,
    }
}

fn build(
    app: &str,
    user: &str,
    tweak: impl FnOnce(&mut Config),
    tdir_override: Option<&Path>,
) -> Fx {
    let tmp = tempfile::Builder::new().prefix(user).tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let tdir =
        TelemetryDir::at(tdir_override.map_or_else(|| root.join("telemetry"), Path::to_path_buf));
    let udir = UpdateDir::at(root.join("updates"));
    let rec = Arc::new(Rec {
        posts: Mutex::default(),
        status: AtomicU16::new(204),
        offline: false.into(),
    });
    let mut cfg = Config {
        release_build: true,
        system: Some(system()),
        endpoint: Some(Endpoint::for_tests("https://telemetry.example.test")),
        forced_off: None,
        dir: Some(tdir.clone()),
        update_dir: Some(udir.clone()),
        installation: Some(appimage(&root)),
        transport: rec.clone(),
        app_version: app.to_owned(),
        started_at: T0,
    };
    tweak(&mut cfg);
    Fx {
        _tmp: tmp,
        root,
        tdir,
        udir,
        rec,
        svc: TelemetryService::new(cfg),
    }
}

fn fx() -> Fx {
    build("0.5.1", "anna", |_| {}, None)
}

fn on(f: &Fx) {
    f.svc.set_choices(HealthReports::On, CrashReports::Off);
}

fn names(f: &Fx) -> Vec<&'static str> {
    store::queue(&f.tdir).iter().map(|e| e.name()).collect()
}

fn posts(f: &Fx) -> Vec<(String, String)> {
    f.rec.posts.lock().unwrap().clone()
}

fn all_bytes(dir: &Path) -> String {
    fn walk(p: &Path, out: &mut String) {
        if p.is_dir() {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                walk(&e.path(), out);
            }
        } else if let Ok(t) = std::fs::read_to_string(p) {
            out.push_str(&t);
        }
    }
    let mut out = String::new();
    walk(dir, &mut out);
    out
}

fn check_ok(f: &Fx, now: i64) {
    f.svc
        .observe(Observation::Check(Ok(CheckOutcome::Available)), now);
}

/// The trial of `version` passed its first frame, replacing `previous`.
fn trial_passed(f: &Fx, version: &str, previous: &str) {
    let mut s = UpdateState::load(&f.udir);
    s.trial = Some(Trial {
        version: version.into(),
        starts: 1,
        ok: true,
    });
    s.kept = Some(Kept {
        version: previous.into(),
        path: f.root.join("previous"),
        max_catalog_schema: 1,
    });
    std::fs::create_dir_all(f.udir.root()).unwrap();
    s.save(&f.udir).unwrap();
}

#[test]
fn service_with_reports_undecided_or_off_records_and_sends_nothing() {
    for choice in [HealthReports::Undecided, HealthReports::Off] {
        let f = fx();
        f.svc.set_choices(choice, CrashReports::Off);
        for step in 0..(48 * 60) {
            let now = T0 + step * 60;
            check_ok(&f, now);
            f.svc.first_frame(UpdateMode::Automatic, now);
            f.svc.tick(now);
        }
        assert!(posts(&f).is_empty(), "{choice:?} sent");
        assert!(!f.tdir.exists(), "{choice:?} stored");
    }
}

#[test]
fn scenario_telemetry_only_listed_events_are_recorded() {
    let f = fx();
    on(&f);
    f.svc.first_frame(UpdateMode::Automatic, T0);
    check_ok(&f, T0);
    f.svc.observe(
        Observation::Download {
            target: "0.5.2",
            result: Ok(()),
        },
        T0,
    );
    trial_passed(&f, "0.5.1", "0.5.0");
    f.svc.first_frame(UpdateMode::Automatic, T0 + 10);
    let names = names(&f);
    for n in [
        "active_day",
        "update_check",
        "update_download",
        "update_install",
    ] {
        assert!(names.contains(&n), "{n} missing from {names:?}");
    }
    assert!(names.iter().all(|n| {
        [
            "active_day",
            "update_check",
            "update_download",
            "update_install",
        ]
        .contains(n)
    }));
}

#[test]
fn scenario_telemetry_successful_update_recorded_by_the_new_version() {
    let f = fx();
    on(&f);
    f.svc.first_frame(UpdateMode::Automatic, T0);
    trial_passed(&f, "0.5.1", "0.5.0");
    f.svc.first_frame(UpdateMode::Automatic, T0 + 5);
    f.svc.first_frame(UpdateMode::Automatic, T0 + 9);
    let installs: Vec<String> = store::queue(&f.tdir)
        .iter()
        .filter(|e| e.name() == "update_install")
        .map(schema::serialize)
        .collect();
    assert_eq!(installs.len(), 1, "recorded once: {installs:?}");
    assert!(installs[0].contains("\"previous\":\"0.5.0\""));
    assert!(installs[0].contains("\"target\":\"0.5.1\""));
    assert!(installs[0].contains("\"result\":\"ok\""));
    assert!(installs[0].contains("\"app\":\"0.5.1\""));
}

#[test]
fn scenario_telemetry_rollback_after_failed_starts_recorded_by_the_restored_version() {
    let f = build("0.5.0", "anna", |_| {}, None);
    on(&f);
    f.svc.first_frame(UpdateMode::Automatic, T0);
    let mut s = UpdateState::load(&f.udir);
    s.last_failure = Some(Failure {
        at: T0,
        version: "0.5.1".into(),
        current: "0.5.0".into(),
        message: "the new version did not start twice in a row".into(),
        reason: FailureReason::Start,
        class: ps_update::ReasonClass::StartFailed,
    });
    std::fs::create_dir_all(f.udir.root()).unwrap();
    s.save(&f.udir).unwrap();
    f.svc.first_frame(UpdateMode::Automatic, T0 + 5);
    let text: Vec<String> = store::queue(&f.tdir)
        .iter()
        .filter(|e| e.name() == "update_install")
        .map(schema::serialize)
        .collect();
    assert_eq!(text.len(), 1);
    for part in [
        "\"previous\":\"0.5.0\"",
        "\"target\":\"0.5.1\"",
        "\"result\":\"rolled_back\"",
        "\"reason\":\"start_failed\"",
    ] {
        assert!(text[0].contains(part), "{part} in {}", text[0]);
    }
}

#[test]
fn scenario_telemetry_one_active_day_per_day() {
    let f = fx();
    on(&f);
    for i in 0..5 {
        f.svc.first_frame(UpdateMode::Automatic, T0 + i * 60);
    }
    assert_eq!(names(&f), ["active_day"]);
    f.svc.first_frame(UpdateMode::Automatic, T0 + DAY);
    assert_eq!(names(&f), ["active_day", "active_day"]);
}

#[test]
fn scenario_telemetry_events_from_before_the_opt_in_are_never_sent() {
    let f = fx();
    f.svc.set_choices(HealthReports::Off, CrashReports::Off);
    // An update was installed while reports were off.
    trial_passed(&f, "0.5.1", "0.5.0");
    f.svc.first_frame(UpdateMode::Automatic, T0);
    check_ok(&f, T0);
    assert!(!f.tdir.exists());
    on(&f);
    f.svc.first_frame(UpdateMode::Automatic, T0 + 3600);
    assert_eq!(
        names(&f),
        ["active_day"],
        "no event about the earlier update"
    );
}

#[test]
fn scenario_telemetry_a_failure_with_a_path_in_its_message_records_only_the_class() {
    let f = fx();
    on(&f);
    f.svc.first_frame(UpdateMode::Automatic, T0);
    let io = ps_update::UpdateError::Io(std::io::Error::other(
        "/home/anna_canary/Photos/IMG_0001.jpg",
    ));
    let mut s = UpdateState::load(&f.udir);
    s.last_failure = Some(Failure {
        at: T0,
        version: "0.5.2".into(),
        current: "0.5.1".into(),
        message: io.to_string(),
        reason: FailureReason::Install,
        class: io.class(),
    });
    std::fs::create_dir_all(f.udir.root()).unwrap();
    s.save(&f.udir).unwrap();
    f.svc.first_frame(UpdateMode::Automatic, T0 + 5);
    f.svc.tick(T0 + 3600);
    let sent = posts(&f);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].1.contains("\"reason\":\"io\""), "{}", sent[0].1);
    let everything = all_bytes(f.tdir.root());
    assert!(!everything.contains("anna_canary") && !everything.contains("IMG_0001"));
}

#[test]
fn scenario_telemetry_every_update_error_maps_to_a_class() {
    use ps_update::{ReasonClass as C, UpdateError as E};
    let all: Vec<(E, C)> = vec![
        (E::DeveloperBuild, C::Other),
        (E::Network("x".into()), C::Network),
        (E::Status(500), C::HttpStatus),
        (
            E::UntrustedRedirect("evil.test".into()),
            C::UntrustedRedirect,
        ),
        (E::TooManyRedirects, C::UntrustedRedirect),
        (E::Insecure("http://x".into()), C::UntrustedRedirect),
        (E::TooLarge(1), C::HashMismatch),
        (E::BadSignature, C::Signature),
        (E::BadManifest("x".into()), C::Signature),
        (E::Mismatch, C::HashMismatch),
        (
            E::NoSpace {
                needed: 2,
                available: 1,
            },
            C::NoSpace,
        ),
        (E::BadServerOverride("x".into()), C::Other),
        (E::StillRunning, C::Other),
        (E::Failed("x".into()), C::Other),
        (E::VersionMismatch("x".into()), C::VersionCheck),
        (
            E::Fallback(PathBuf::from("/home/anna/Downloads/x")),
            C::OsRefused,
        ),
        (E::Stopped, C::Other),
        (E::Io(std::io::Error::other("x")), C::Io),
    ];
    for (e, class) in all {
        assert_eq!(e.class(), class, "{e}");
        assert!(ps_update::ReasonClass::ALL.contains(&e.class()));
    }
}

fn canary_events(f: &Fx, now: i64) {
    f.svc.first_frame(UpdateMode::Automatic, now);
    check_ok(f, now);
    f.svc.observe(
        Observation::Download {
            target: "0.5.2",
            result: Ok(()),
        },
        now,
    );
}

#[test]
fn scenario_telemetry_reports_from_two_installations_are_indistinguishable() {
    let a = build("0.5.1", "anna_laptop", |_| {}, None);
    let b = build("0.5.1", "bob_desktop_other", |_| {}, None);
    for (f, seed) in [
        (&a, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
        (&b, "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"),
    ] {
        on(f);
        let mut s = UpdateState::load(&f.udir);
        s.rollout_seed = Some(seed.into());
        std::fs::create_dir_all(f.udir.root()).unwrap();
        s.save(&f.udir).unwrap();
        canary_events(f, T0);
    }
    let sa = a.svc.snapshot(UpdateMode::Automatic, T0);
    let sb = b.svc.snapshot(UpdateMode::Automatic, T0);
    assert!(sa.waiting.is_some());
    assert_eq!(sa.waiting, sb.waiting, "byte-identical");
}

#[test]
fn scenario_telemetry_rollout_seed_and_bucket_never_appear() {
    let f = fx();
    on(&f);
    let seed = "0123456789abcdef0123456789abcdef";
    let mut s = UpdateState::load(&f.udir);
    s.rollout_seed = Some(seed.into());
    std::fs::create_dir_all(f.udir.root()).unwrap();
    s.save(&f.udir).unwrap();
    canary_events(&f, T0);
    trial_passed(&f, "0.5.1", "0.5.0");
    f.svc.first_frame(UpdateMode::Automatic, T0 + 5);
    f.svc.tick(T0 + 3600);
    assert_eq!(posts(&f).len(), 1);
    let everything = format!("{}{}", all_bytes(f.tdir.root()), posts(&f)[0].1);
    assert!(
        !everything.contains(seed)
            && !everything.contains("seed")
            && !everything.contains("bucket")
    );
    assert!(!everything.contains("beta") && !everything.contains("channel"));
}

#[test]
fn scenario_telemetry_canary_strings_never_appear() {
    let f = build("0.5.1", "CANARY_user_name", |_| {}, None);
    on(&f);
    canary_events(&f, T0);
    f.svc.tick(T0 + 3600);
    let everything = format!("{}{}", all_bytes(f.tdir.root()), posts(&f)[0].1);
    assert!(!everything.contains("CANARY"));
    assert!(!everything.contains(f.root.to_string_lossy().as_ref()));
}

#[test]
fn scenario_telemetry_one_report_a_day() {
    let f = fx();
    on(&f);
    let mut times = Vec::new();
    for half_hour in 0..(72 * 2) {
        let now = T0 + half_hour * 1800;
        if half_hour % 48 == 0 {
            f.svc.first_frame(UpdateMode::Automatic, now);
            check_ok(&f, now);
        }
        let before = posts(&f).len();
        f.svc.tick(now);
        if posts(&f).len() > before {
            times.push(now);
        }
    }
    assert!((2..=3).contains(&times.len()), "{times:?}");
    assert!(
        times.iter().all(|t| *t >= T0 + 60),
        "none in the first 60 s"
    );
    assert!(times.windows(2).all(|w| w[1] - w[0] >= DAY), "{times:?}");
}

#[test]
fn scenario_telemetry_nothing_in_the_first_minute() {
    let f = fx();
    on(&f);
    f.svc.first_frame(UpdateMode::Automatic, T0);
    f.svc.tick(T0 + 59);
    assert!(posts(&f).is_empty());
    f.svc.tick(T0 + 61);
    assert_eq!(posts(&f).len(), 1);
}

#[test]
fn scenario_telemetry_empty_queue_sends_nothing() {
    let f = fx();
    on(&f);
    for i in 0..48 {
        f.svc.tick(T0 + 120 + i * 3600);
    }
    assert!(posts(&f).is_empty());
}

#[test]
fn scenario_telemetry_offline_for_a_month() {
    let f = fx();
    on(&f);
    f.rec.offline.store(true, Ordering::SeqCst);
    let mut attempts = Vec::new();
    for day in 0..40 {
        let base = T0 + day * DAY;
        f.svc.first_frame(UpdateMode::Automatic, base);
        for hour in 0..24 {
            let now = base + hour * 3600 + 120;
            let before = store::load_state(&f.tdir).last_attempt;
            f.svc.tick(now);
            let after = store::load_state(&f.tdir).last_attempt;
            if after != before {
                attempts.push(now);
            }
        }
    }
    assert!(
        attempts.windows(2).all(|w| w[1] - w[0] >= DAY),
        "{attempts:?}"
    );
    assert!(attempts.len() <= 40);
    let today = schema::Day::from_epoch(T0 + 39 * DAY).epoch_days();
    let queue = store::queue(&f.tdir);
    assert!(!queue.is_empty());
    assert!(queue.iter().all(|e| today - e.day().epoch_days() <= 30));
}

#[test]
fn scenario_telemetry_collector_retired() {
    let f = fx();
    on(&f);
    f.rec.status.store(410, Ordering::SeqCst);
    f.svc.first_frame(UpdateMode::Automatic, T0);
    f.svc.tick(T0 + 120);
    assert_eq!(posts(&f).len(), 1);
    for day in 1..8 {
        let now = T0 + day * DAY;
        f.svc.first_frame(UpdateMode::Automatic, now);
        f.svc.tick(now + 120);
    }
    assert_eq!(posts(&f).len(), 1, "nothing more after 410");
    assert!(f.svc.snapshot(UpdateMode::Automatic, T0 + 8 * DAY).stopped);
    // A newer version tries again.
    let newer = build("0.5.2", "anna", |_| {}, Some(f.tdir.root()));
    on(&newer);
    newer.rec.status.store(204, Ordering::SeqCst);
    newer.svc.first_frame(UpdateMode::Automatic, T0 + 9 * DAY);
    newer.svc.tick(T0 + 9 * DAY + 120);
    assert_eq!(posts(&newer).len(), 1);
}

#[test]
fn scenario_telemetry_off_deletes_the_queue_and_stops_sending() {
    let f = fx();
    on(&f);
    canary_events(&f, T0);
    assert!(f.tdir.queue_file().exists());
    f.svc.set_choices(HealthReports::Off, CrashReports::Off);
    assert!(
        !f.tdir.queue_file().exists(),
        "the queue is deleted at once"
    );
    for i in 0..(48 * 60) {
        let now = T0 + 120 + i * 60;
        check_ok(&f, now);
        f.svc.tick(now);
    }
    assert!(posts(&f).is_empty(), "not even an opt-out message");
    assert!(!f.tdir.queue_file().exists());
}

#[test]
fn scenario_telemetry_environment_override() {
    let f = build(
        "0.5.1",
        "anna",
        |c| c.forced_off = Some("DO_NOT_TRACK"),
        None,
    );
    on(&f);
    canary_events(&f, T0);
    f.svc.tick(T0 + 3600);
    assert!(posts(&f).is_empty() && !f.tdir.exists());
    assert_eq!(
        f.svc.availability(),
        Availability::ForcedOff("DO_NOT_TRACK")
    );
    assert_eq!(
        f.svc.unavailable_text().as_deref(),
        Some("Switched off by your system (DO_NOT_TRACK)")
    );
}

#[test]
fn scenario_telemetry_cli_and_developer_builds_stay_silent() {
    // A developer build has no address and is not a release build.
    let f = build(
        "0.5.1",
        "anna",
        |c| {
            c.release_build = false;
            c.endpoint = None;
        },
        None,
    );
    on(&f);
    for i in 0..(48 * 60) {
        let now = T0 + i * 60;
        canary_events(&f, now);
        f.svc.tick(now);
    }
    assert!(posts(&f).is_empty() && !f.tdir.exists());
    assert_eq!(f.svc.availability(), Availability::DeveloperBuild);
    // The built-in address is never used by a developer build.
    assert!(Endpoint::resolve(false, "https://t.example.test", None).is_none());
    // The CLI names neither the crate nor the service.
    let cli = Path::new(env!("CARGO_MANIFEST_DIR")).join("../photosquirrel-cli/src");
    let text = all_bytes(&cli).to_lowercase();
    assert!(!text.contains("ps_telemetry") && !text.contains("telemetryservice"));
}

#[test]
fn scenario_telemetry_no_address_means_no_reports() {
    let f = build("0.5.1", "anna", |c| c.endpoint = None, None);
    on(&f);
    for i in 0..(48 * 60) {
        let now = T0 + i * 60;
        canary_events(&f, now);
        f.svc.tick(now);
    }
    assert!(posts(&f).is_empty() && !f.tdir.exists());
    assert_eq!(f.svc.availability(), Availability::NoAddress);
    assert!(
        f.svc
            .unavailable_text()
            .unwrap()
            .contains("can't be sent yet")
    );
}

#[test]
fn scenario_telemetry_sent_bytes_equal_shown_bytes() {
    let f = fx();
    on(&f);
    canary_events(&f, T0);
    let waiting = f.svc.snapshot(UpdateMode::Automatic, T0).waiting.unwrap();
    f.svc.tick(T0 + 3600);
    let sent = posts(&f);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, waiting);
    let snap = f.svc.snapshot(UpdateMode::Automatic, T0 + 3600);
    assert_eq!(snap.sent[0].body, sent[0].1);
    assert!(snap.waiting.is_none(), "the queue was emptied");
    assert!(sent[0].0.ends_with("/v1/report"));
    assert!(schema::parse_report(&sent[0].1).is_ok());
}

#[test]
fn scenario_telemetry_example_before_opting_in() {
    let f = fx();
    let snap = f.svc.snapshot(UpdateMode::Automatic, T0);
    assert!(snap.waiting.is_none());
    assert!(schema::parse_report(&snap.example).is_ok());
    assert!(posts(&f).is_empty() && !f.tdir.exists());
}

// ---- the request itself ---------------------------------------------------------------------------------------

/// A loopback server that records each request (head and body) and answers with `status` and an optional
/// `Location`.
fn server(status: u16, location: Option<String>) -> (String, Arc<Mutex<Vec<(String, Vec<u8>)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push((head, body));
            let mut out = stream;
            let loc = location
                .as_ref()
                .map(|l| format!("Location: {l}\r\n"))
                .unwrap_or_default();
            let _ = write!(
                out,
                "HTTP/1.1 {status} X\r\n{loc}Content-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
    });
    (url, seen)
}

fn real(url: &str) -> Fx {
    let url = url.to_owned();
    build(
        "0.5.1",
        "anna",
        move |c| {
            c.transport = Arc::new(ps_telemetry::send::Http::new());
            c.endpoint = Endpoint::resolve(true, "", Some(&url));
        },
        None,
    )
}

#[test]
fn scenario_telemetry_request_carries_no_identifiers() {
    let (url, seen) = server(204, None);
    let f = real(&url);
    on(&f);
    canary_events(&f, T0);
    let shown = f.svc.snapshot(UpdateMode::Automatic, T0).waiting.unwrap();
    f.svc.tick(T0 + 3600);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let head = seen[0].0.to_lowercase();
    assert!(head.starts_with("post /v1/report http/1.1"), "{head}");
    assert!(!head.contains('?'), "no query string");
    assert!(head.contains("user-agent: photosquirrel\r\n"));
    assert!(
        !head.contains("cookie") && !head.contains("authorization") && !head.contains("referer")
    );
    assert_eq!(String::from_utf8(seen[0].1.clone()).unwrap(), shown);
}

#[test]
fn scenario_telemetry_redirect_refused() {
    let (url, seen) = server(302, Some("http://127.0.0.1:1/elsewhere".into()));
    let f = real(&url);
    on(&f);
    canary_events(&f, T0);
    f.svc.tick(T0 + 3600);
    assert_eq!(seen.lock().unwrap().len(), 1, "no second request");
    let snap = f.svc.snapshot(UpdateMode::Automatic, T0 + 3600);
    assert!(
        snap.sent.is_empty() && snap.waiting.is_some(),
        "the send counts as failed"
    );
}

#[test]
fn scenario_telemetry_update_request_unchanged_by_reports() {
    use ps_update::testing::{Route, TestServer, envelope, sample_manifest, updater};
    let mut requests = Vec::new();
    for reports in [true, false] {
        let server = TestServer::start();
        let m = sample_manifest(
            "0.5.2",
            &[("linux-x86_64", "appimage", b"payload".as_slice())],
        );
        server.route(
            "/update-manifest.json",
            Route::Body(envelope(&m).into_bytes()),
        );
        let tmp = tempfile::tempdir().unwrap();
        let up = updater(&server, &tmp.path().join("updates"), "0.5.1");
        let f = fx();
        if reports {
            on(&f);
        }
        let _ = up.check_with(
            T0,
            ps_service::updates::CheckOptions {
                channel: ps_model::settings::UpdateChannel::Stable,
                manual: false,
            },
        );
        requests.push(
            server
                .requests()
                .into_iter()
                .map(|r| {
                    (
                        r.path,
                        r.query,
                        r.headers
                            .into_iter()
                            .filter(|(k, _)| k != "host")
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>(),
        );
    }
    assert!(!requests[0].is_empty());
    assert_eq!(requests[0], requests[1]);
}

#[test]
fn scenario_telemetry_health_reports_on_does_not_enable_crash_reports() {
    let f = fx();
    f.svc.set_choices(HealthReports::On, CrashReports::Off);
    assert_eq!(f.svc.crash(), CrashReports::Off);
    assert!(f.svc.pending_crash(T0).is_none());
    // A stored crash with the choice off is never offered or sent.
    std::fs::create_dir_all(f.tdir.crash_dir()).unwrap();
    f.svc.tick(T0 + 3600);
    assert!(posts(&f).is_empty());
}
