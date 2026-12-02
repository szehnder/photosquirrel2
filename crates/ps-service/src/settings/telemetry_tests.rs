//! Spec `settings`, "Telemetry settings" (ADR-0130).

#![allow(clippy::unwrap_used)]

use ps_model::settings::{CrashReports, HealthReports, ThemeSetting, UpdateMode};

use super::*;

fn temp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn scenario_settings_defaults_are_undecided_and_off() {
    let dir = temp();
    let loaded = SettingsStore::in_dir(dir.path()).load();
    assert_eq!(
        loaded.settings.telemetry.health_reports,
        HealthReports::Undecided
    );
    assert_eq!(loaded.settings.telemetry.crash_reports, CrashReports::Off);
}

#[test]
fn scenario_settings_older_settings_file_upgraded_without_opting_in() {
    let dir = temp();
    let store = SettingsStore::in_dir(dir.path());
    std::fs::write(
        store.path(),
        "settings_version = 4\n[appearance]\ntheme = \"light\"\n[updates]\nmode = \"automatic\"\n",
    )
    .unwrap();
    let s = store.load().settings;
    assert_eq!(s.telemetry.health_reports, HealthReports::Undecided);
    assert_eq!(s.telemetry.crash_reports, CrashReports::Off);
    assert_eq!(s.updates.mode, UpdateMode::Automatic);
    assert_eq!(s.appearance.theme, ThemeSetting::Light);
    store.save(&s).unwrap();
    let text = std::fs::read_to_string(store.path()).unwrap();
    assert!(text.contains("settings_version = 5"), "{text}");
}

#[test]
fn scenario_settings_unknown_telemetry_value_behaves_as_off() {
    let dir = temp();
    let store = SettingsStore::in_dir(dir.path());
    std::fs::write(
        store.path(),
        "settings_version = 5\n[telemetry]\nhealth_reports = \"yes\"\n",
    )
    .unwrap();
    let loaded = store.load();
    assert!(loaded.recovered.is_none());
    assert_eq!(loaded.settings.telemetry.health_reports, HealthReports::Off);
    assert!(
        validate(&loaded.settings)
            .iter()
            .any(|e| e.key == "telemetry.health_reports")
    );
}

#[test]
fn scenario_settings_choice_persists_across_restart() {
    let dir = temp();
    let store = SettingsStore::in_dir(dir.path());
    store
        .update(|s| s.telemetry.set_health(HealthReports::On))
        .unwrap();
    let restarted = SettingsStore::in_dir(dir.path()).load();
    assert_eq!(
        restarted.settings.telemetry.health_reports,
        HealthReports::On
    );
}

#[test]
fn scenario_settings_consent_is_kept_for_the_address_it_was_given_for() {
    let dir = temp();
    let store = SettingsStore::in_dir(dir.path());
    // A file from a build without an address: "on" and no address recorded.
    std::fs::write(
        store.path(),
        "settings_version = 5\n[telemetry]\nhealth_reports = \"on\"\ncrash_reports = \"always\"\n",
    )
    .unwrap();
    let mut s = store.load().settings;
    assert_eq!(s.telemetry.health_reports, HealthReports::On);
    assert_eq!(s.telemetry.consent_endpoint, "");
    // Answering for an address withdraws the old answers first, then records the new one.
    s.telemetry
        .set_health_for(HealthReports::On, "https://t.example.test");
    assert_eq!(s.telemetry.health_reports, HealthReports::On);
    assert_eq!(s.telemetry.crash_reports, CrashReports::Off);
    store.save(&s).unwrap();
    let again = store.load().settings;
    assert_eq!(again.telemetry.consent_endpoint, "https://t.example.test");
    assert_eq!(again.telemetry.health_reports, HealthReports::On);
    // The same address keeps the other answer; another address withdraws it.
    let mut t = again.telemetry;
    t.set_crash_for(CrashReports::Ask, "https://t.example.test");
    assert_eq!(t.health_reports, HealthReports::On);
    t.set_crash_for(CrashReports::Ask, "https://u.example.test");
    assert_eq!(t.health_reports, HealthReports::Undecided);
    assert_eq!(t.crash_reports, CrashReports::Ask);
}
