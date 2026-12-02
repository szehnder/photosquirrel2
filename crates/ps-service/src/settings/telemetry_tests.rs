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
