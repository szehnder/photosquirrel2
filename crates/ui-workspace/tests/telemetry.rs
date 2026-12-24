//! Headless UI tests of reports in the app (spec `telemetry`, `settings` "Privacy group in the settings window";
//! ADR-0130): the one-time question, the Privacy group, "See exactly what is sent" and the crash card. The
//! telemetry service records its requests instead of opening a socket, and app time is the executor's clock.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;

use gpui_kit::TestAppContext;
use ps_model::settings::{CrashReports, HealthReports, UpdateMode};
use support::*;
use ui_workspace::settings::AppSettings;

fn health(cx: &mut gpui_kit::VisualTestContext) -> HealthReports {
    cx.update(|_, cx| AppSettings::get(cx).telemetry.health_reports)
}

fn later_start(dirs: &Dirs, extra: &str) {
    write_settings(
        dirs,
        &format!("settings_version = 5\n[updates]\nmode = \"automatic\"\n{extra}"),
    );
}

#[gpui_kit::test]
fn scenario_telemetry_not_asked_on_first_launch(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    init_app(cx, Arc::new(FakeBackend::default()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    assert!(
        exists("updates-question", &mut cx),
        "the update question is asked"
    );
    click("updates-question-yes", &mut cx);
    idle_minutes(&mut cx, 10);
    assert!(
        !exists("telemetry-question", &mut cx),
        "not in this session"
    );
    assert_eq!(health(&mut cx), HealthReports::Undecided);
    assert!(tel.posts().is_empty() && !tel.stored());
}

#[gpui_kit::test]
fn scenario_telemetry_asked_once_at_a_later_start_with_no_default(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.run_until_parked();
    assert!(exists("telemetry-question", &mut cx));
    assert_eq!(
        label("telemetry-question-title", &mut cx).as_deref(),
        Some(ui_workspace::telemetry_ui::QUESTION_TITLE)
    );
    assert!(exists("telemetry-question-yes", &mut cx) && exists("telemetry-question-no", &mut cx));
    // Enter and Space answer nothing: no button has focus.
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert_eq!(health(&mut cx), HealthReports::Undecided);
    assert!(exists("telemetry-question", &mut cx), "still asked");
    assert!(tel.posts().is_empty() && !tel.stored());
}

#[gpui_kit::test]
fn scenario_telemetry_not_asked_while_reports_cannot_be_sent(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let _tel = telemetry(cx, false);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    idle_minutes(&mut cx, 5);
    assert!(
        !exists("telemetry-question", &mut cx),
        "no question while this version cannot send"
    );
    assert_eq!(health(&mut cx), HealthReports::Undecided);
}

#[gpui_kit::test]
fn scenario_telemetry_closing_the_card_means_no(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.run_until_parked();
    assert!(exists("telemetry-question", &mut cx));
    click("telemetry-question-close", &mut cx);
    assert_eq!(health(&mut cx), HealthReports::Off);
    assert!(!exists("telemetry-question", &mut cx));
    wait_until(&mut cx, "the settings file", |_| {
        dirs.store().load().settings.telemetry.health_reports == HealthReports::Off
    });
    // A restart reads off: the question is not asked again, and two days pass without a request.
    idle_minutes(&mut cx, 48 * 60);
    assert!(tel.posts().is_empty() && !tel.stored());
}

#[gpui_kit::test]
fn scenario_telemetry_default_installation_sends_and_records_nothing(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    init_app(cx, Arc::new(FakeBackend::default()), Some(&dirs));
    let updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    click("updates-question-yes", &mut cx);
    cx.update(|_, cx| ui_workspace::telemetry_ui::first_frame(cx));
    idle_minutes(&mut cx, 48 * 60);
    assert!(tel.posts().is_empty(), "no telemetry request");
    assert!(!tel.stored(), "the queue does not exist");
    assert_eq!(health(&mut cx), HealthReports::Undecided);
    // The update check itself still went to the manifest address only.
    for url in updates.recorded.lock().unwrap().iter() {
        assert_eq!(url, ps_update::build::MANIFEST_URL);
    }
}

#[gpui_kit::test]
fn scenario_settings_privacy_group_shows_the_state(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "[telemetry]\nhealth_reports = \"off\"\n");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let _tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.dispatch_action(ui_workspace::actions::OpenSettings);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| shell.read(cx).settings_window().is_some()));
    assert!(exists("settings-privacy-group", &mut cx));
    assert!(
        exists("setting-telemetry.health_reports", &mut cx),
        "the switch"
    );
    assert_eq!(health(&mut cx), HealthReports::Off);
    assert_eq!(
        label("settings-privacy-last", &mut cx).as_deref(),
        Some("Nothing has been sent")
    );
    assert_eq!(
        label("settings-privacy-see", &mut cx).as_deref(),
        Some(ui_workspace::telemetry_ui::SEE_SENT)
    );
    let settings = cx.update(|_, cx| shell.read(cx).settings_window().cloned().unwrap());
    let keys = cx.update(|_, cx| settings.read(cx).visible_keys(cx));
    assert!(
        keys.contains(&"telemetry.crash_reports"),
        "the crash-report choice"
    );
    assert_eq!(
        cx.update(|_, cx| AppSettings::get(cx).telemetry.crash_reports),
        CrashReports::Off
    );
}

#[gpui_kit::test]
fn scenario_settings_search_finds_the_privacy_settings(cx: &mut TestAppContext) {
    init_app(cx, Arc::new(FakeBackend::default()), None);
    let (shell, mut cx) = open(cx);
    cx.simulate_keystrokes("secondary-,");
    cx.simulate_input("telemetry");
    cx.run_until_parked();
    let settings = cx.update(|_, cx| shell.read(cx).settings_window().cloned().unwrap());
    let keys = cx.update(|_, cx| settings.read(cx).visible_keys(cx));
    assert!(keys.contains(&"telemetry.health_reports"), "{keys:?}");
    assert!(keys.contains(&"telemetry.crash_reports"), "{keys:?}");
    assert!(exists("setting-telemetry.health_reports", &mut cx));
}

#[gpui_kit::test]
fn scenario_settings_reports_cannot_be_sent_yet(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "[telemetry]\nhealth_reports = \"on\"\n");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, false);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    idle_minutes(&mut cx, 48 * 60);
    assert!(tel.posts().is_empty() && !tel.stored());
    cx.dispatch_action(ui_workspace::actions::OpenSettings);
    cx.run_until_parked();
    let text = label("settings-privacy-unavailable", &mut cx).expect("the reason is shown");
    assert!(text.contains("can't be sent yet in this version"), "{text}");
}

#[gpui_kit::test]
fn scenario_telemetry_example_before_opting_in(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.run_until_parked();
    click("telemetry-question-see", &mut cx);
    wait_until(&mut cx, "the example", |cx| {
        exists("telemetry-sent-example", cx)
    });
    let example = label("telemetry-sent-example", &mut cx).unwrap();
    assert!(ps_telemetry_parse(&example), "{example}");
    assert!(!exists("telemetry-sent-waiting", &mut cx));
    assert!(cx.update(|_, cx| shell.read(cx).sent_dialog().is_some()));
    assert_eq!(health(&mut cx), HealthReports::Undecided);
    assert!(tel.posts().is_empty() && !tel.stored());
}

fn ps_telemetry_parse(text: &str) -> bool {
    // An example is a real report: the strict schema reads it back.
    serde_json::from_str::<serde_json::Value>(text)
        .is_ok_and(|v| v["schema"] == 1 && v["events"].as_array().is_some_and(|e| !e.is_empty()))
}

#[gpui_kit::test]
fn scenario_telemetry_sent_bytes_equal_shown_bytes(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(
        &dirs,
        "[telemetry]\nhealth_reports = \"on\"\nconsent_endpoint = \"https://telemetry.example.test\"\n",
    );
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.update(|_, cx| ui_workspace::telemetry_ui::first_frame(cx));
    cx.run_until_parked();
    wait_until(&mut cx, "the queue", |cx| {
        cx.update(|_, cx| {
            ui_workspace::telemetry_ui::TelemetryHub::model(cx)
                .and_then(|m| m.read(cx).snapshot().map(|s| s.waiting.is_some()))
                .unwrap_or(false)
        })
    });
    shell.update_in(&mut cx, |s, window, cx| s.open_sent_dialog(window, cx));
    wait_until(&mut cx, "the waiting report", |cx| {
        exists("telemetry-sent-waiting", cx)
    });
    let shown = label("telemetry-sent-waiting", &mut cx).unwrap();
    // Time passes: the daily send happens, once, after the first minute.
    idle_minutes(&mut cx, 5);
    let posts = tel.posts();
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert_eq!(posts[0].1, shown, "the body sent is the text shown");
    wait_until(&mut cx, "the sent report", |cx| {
        exists("telemetry-sent-last-0", cx)
    });
    assert_eq!(label("telemetry-sent-last-0", &mut cx).unwrap(), shown);
}

#[gpui_kit::test]
fn scenario_telemetry_nothing_sent_until_the_user_says_so(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(
        &dirs,
        "[telemetry]\ncrash_reports = \"ask\"\nconsent_endpoint = \"https://telemetry.example.test\"\n",
    );
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let text = ps_service::telemetry::testing::store_sample_crash(
        &tel.root,
        ps_service::updates::now_secs(),
    );
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    wait_until(&mut cx, "the crash card", |cx| {
        exists("telemetry-crash", cx)
    });
    assert_eq!(label("telemetry-crash-report", &mut cx).unwrap(), text);
    assert!(
        tel.posts().is_empty(),
        "nothing is sent while the card is open"
    );
    cx.simulate_keystrokes("enter");
    assert!(exists("telemetry-crash", &mut cx), "no default answer");
    click("telemetry-crash-discard", &mut cx);
    idle_minutes(&mut cx, 48 * 60);
    assert!(tel.posts().is_empty());
    assert!(!exists("telemetry-crash", &mut cx));
    assert!(
        !tel.root
            .join("telemetry/crashes")
            .read_dir()
            .unwrap()
            .any(|_| true),
        "the report is deleted"
    );
}

#[gpui_kit::test]
fn scenario_telemetry_send_transmits_the_shown_bytes(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(
        &dirs,
        "[telemetry]\ncrash_reports = \"ask\"\nconsent_endpoint = \"https://telemetry.example.test\"\n",
    );
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let text = ps_service::telemetry::testing::store_sample_crash(
        &tel.root,
        ps_service::updates::now_secs(),
    );
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    wait_until(&mut cx, "the crash card", |cx| {
        exists("telemetry-crash", cx)
    });
    let shown = label("telemetry-crash-report", &mut cx).unwrap();
    click("telemetry-crash-send", &mut cx);
    wait_until(&mut cx, "the request", |_| !tel.posts().is_empty());
    let posts = tel.posts();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].1, shown);
    assert_eq!(posts[0].1, text);
    assert!(posts[0].0.ends_with("/v1/crash"));
    assert!(!exists("telemetry-crash", &mut cx));
    let _ = UpdateMode::Off;
}

// ---- consent belongs to an address ------------------------------------------------------------------------------

#[gpui_kit::test]
fn scenario_settings_reports_switch_is_disabled_while_there_is_no_address(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(&dirs, "[telemetry]\nhealth_reports = \"off\"\n");
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, false);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.dispatch_action(ui_workspace::actions::OpenSettings);
    cx.run_until_parked();
    assert!(label("settings-privacy-unavailable", &mut cx).is_some());
    // Neither the switch nor the crash choice answers anything: nobody can record an "On" that was never real.
    click("setting-switch-telemetry.health_reports", &mut cx);
    click("setting-choice-telemetry.crash_reports-2", &mut cx);
    cx.run_until_parked();
    assert_eq!(health(&mut cx), HealthReports::Off);
    assert_eq!(
        cx.update(|_, cx| AppSettings::get(cx).telemetry.crash_reports),
        CrashReports::Off
    );
    assert_eq!(
        cx.update(|_, cx| AppSettings::get(cx).telemetry.consent_endpoint.clone()),
        ""
    );
    assert!(tel.posts().is_empty() && !tel.stored());
}

#[gpui_kit::test]
fn scenario_telemetry_an_on_without_an_address_is_asked_again_when_one_exists(
    cx: &mut TestAppContext,
) {
    // A settings file from a build that had no address: "on" and nothing recorded about where.
    let dirs = Dirs::new();
    later_start(
        &dirs,
        "[telemetry]\nhealth_reports = \"on\"\ncrash_reports = \"always\"\n",
    );
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.run_until_parked();
    assert!(
        exists("telemetry-question", &mut cx),
        "the old on is not an answer about this address"
    );
    assert_eq!(tel.service.health(), HealthReports::Undecided);
    assert_eq!(tel.service.crash(), CrashReports::Off);
    idle_minutes(&mut cx, 48 * 60);
    assert!(tel.posts().is_empty() && !tel.stored());
    // Answering records the address the answer is for.
    click("telemetry-question-yes", &mut cx);
    assert_eq!(health(&mut cx), HealthReports::On);
    assert_eq!(
        cx.update(|_, cx| AppSettings::get(cx).telemetry.consent_endpoint.clone()),
        ps_service::telemetry::testing::TEST_HOST
    );
    assert_eq!(
        cx.update(|_, cx| AppSettings::get(cx).telemetry.crash_reports),
        CrashReports::Off,
        "the old crash choice is withdrawn, not revived"
    );
}

#[gpui_kit::test]
fn scenario_telemetry_an_on_given_for_another_address_is_asked_again(cx: &mut TestAppContext) {
    let dirs = Dirs::new();
    later_start(
        &dirs,
        "[telemetry]\nhealth_reports = \"on\"\nconsent_endpoint = \"https://old.example.test\"\n",
    );
    init_app(cx, Arc::new(FakeBackend::small_corpus()), Some(&dirs));
    let _updates = updates_recorded(cx);
    let tel = telemetry(cx, true);
    let (shell, mut cx) = open(cx);
    wait_loaded(&shell, &mut cx);
    cx.run_until_parked();
    assert!(exists("telemetry-question", &mut cx));
    assert_eq!(tel.service.health(), HealthReports::Undecided);
    assert!(tel.posts().is_empty() && !tel.stored());
}
