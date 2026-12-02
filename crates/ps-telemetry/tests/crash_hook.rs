//! Spec `telemetry` "Crash report contents": a panic's report holds the location and the stack, never its message.
//! Its own test binary: the panic hook is process-wide.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use ps_telemetry::crash;
use ps_telemetry::schema::{self, Arch, Family, Kind, Os, System, Version};
use ps_telemetry::store::TelemetryDir;

fn system() -> System {
    System {
        os: Os {
            family: Family::Linux,
            distribution: None,
            version: None,
        },
        arch: Arch::X86_64,
        kind: Kind::Appimage,
    }
}

#[inline(never)]
fn boom(secret: &str) {
    panic!("failed to open {secret}");
}

#[test]
fn scenario_telemetry_panic_message_with_a_user_path_is_not_included() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = TelemetryDir::at(tmp.path().join("telemetry"));
    crash::install_hook(dir.clone(), system(), Version::new("0.5.1").unwrap());

    // Crash reports off: a panic writes nothing.
    crash::set_enabled(false);
    let _ = std::thread::Builder::new()
        .name("ps-scan-walk-1".into())
        .spawn(|| boom("/home/anna_canary/Photos/IMG_0001.jpg"))
        .unwrap()
        .join();
    assert!(
        crash::files(&dir).is_empty(),
        "nothing while crash reports are off"
    );

    // On: the report holds the place and the stack only.
    crash::set_enabled(true);
    let _ = std::thread::Builder::new()
        .name("ps-scan-walk-1".into())
        .spawn(|| boom("/home/anna_canary/Photos/IMG_0001.jpg"))
        .unwrap()
        .join();
    let files = crash::files(&dir);
    assert_eq!(files.len(), 1);
    let text = std::fs::read_to_string(&files[0]).unwrap();
    for leaked in [
        "anna_canary",
        "Photos",
        "IMG_0001",
        "failed to open",
        "/home",
    ] {
        assert!(!text.contains(leaked), "{leaked} in {text}");
    }
    let report = schema::parse_crash(&text).expect("a valid crash report");
    assert_eq!(report.thread, schema::ThreadRole::Scan);
    assert_eq!(report.app.as_str(), "0.5.1");
    assert!(!report.stack.is_empty());
    if let Some(location) = &report.location {
        assert!(
            location.as_str().ends_with("crash_hook.rs:28:5")
                || location.as_str().contains("crash_hook.rs")
        );
        assert!(!location.as_str().starts_with('/'));
    }
}
