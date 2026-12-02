//! Spec `telemetry` "Crash report reviewed before sending": the daily limit with crash reports on "always".
//! Its own test binary: crash capture has process-wide state.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use ps_model::settings::{CrashReports, HealthReports};
use ps_service::telemetry::TelemetryService;
use ps_service::telemetry::testing::{Recorder, config, store_sample_crash};

#[test]
fn scenario_telemetry_at_most_five_crash_reports_a_day() {
    let tmp = tempfile::tempdir().unwrap();
    let recorder = Arc::new(Recorder::default());
    let cfg = config(tmp.path(), recorder.clone(), "0.5.1", true);
    let started = cfg.started_at;
    let svc = TelemetryService::new(cfg);
    svc.set_choices(HealthReports::Off, CrashReports::Always);
    for i in 0..8 {
        store_sample_crash(tmp.path(), started + i);
    }
    svc.tick(started + 120);
    let crashes = |r: &Recorder| {
        r.posts
            .lock()
            .unwrap()
            .iter()
            .filter(|(u, _)| u.ends_with("/v1/crash"))
            .count()
    };
    assert_eq!(crashes(&recorder), 5, "five on the first day");
    let left = std::fs::read_dir(tmp.path().join("telemetry/crashes"))
        .unwrap()
        .count();
    assert_eq!(left, 3, "the rest wait");
    // Within the same day nothing more is sent.
    svc.tick(started + 3600);
    assert_eq!(crashes(&recorder), 5);
    // The next day's slot sends the rest.
    svc.tick(started + 2 * 86_400);
    assert_eq!(crashes(&recorder), 8);
    // Crash reports off: stored reports are deleted and nothing is captured or sent.
    store_sample_crash(tmp.path(), started + 3 * 86_400);
    svc.set_choices(HealthReports::Off, CrashReports::Off);
    // Only the app's own report files go; the (now empty) folder may stay.
    assert!(
        std::fs::read_dir(tmp.path().join("telemetry/crashes")).map_or(true, |d| d
            .flatten()
            .all(|e| e.path().extension() != Some("json".as_ref()))),
        "no report file is left"
    );
    svc.tick(started + 5 * 86_400);
    assert_eq!(crashes(&recorder), 8);
}
