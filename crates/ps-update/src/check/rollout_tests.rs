//! Staged rollout, revisions, withdrawal and channels through whole checks (spec `app-updates`, ADR-0131).
//! Manifests are signed with the test key and served by the loopback test server; nothing leaves the machine.

use super::*;
use crate::testing::{
    Route, TestServer, TestSigner, envelope, sample_manifest, seed_with_bucket, set_seed,
    with_rollout,
};
use ps_model::settings::UpdateChannel;

const START: i64 = 1_796_000_000;
const H: i64 = 3_600;
const STEPS: [(u32, u8); 3] = [(0, 5), (48, 25), (120, 100)];
const SCHEDULED: CheckOptions = CheckOptions {
    channel: UpdateChannel::Stable,
    manual: false,
};
const MANUAL: CheckOptions = CheckOptions {
    channel: UpdateChannel::Stable,
    manual: true,
};
const BETA: CheckOptions = CheckOptions {
    channel: UpdateChannel::Beta,
    manual: false,
};

fn plain(version: &str) -> Manifest {
    sample_manifest(version, &[("linux-x86_64", "appimage", b"the package")])
}

fn ramp(version: &str) -> Manifest {
    with_rollout(plain(version), START, &STEPS)
}

fn serve(server: &TestServer, m: &Manifest) {
    server.route(
        "/update-manifest.json",
        Route::Body(envelope(m).into_bytes()),
    );
}

fn serve_beta(server: &TestServer, m: &Manifest) {
    server.route(
        "/beta/update-manifest.json",
        Route::Body(envelope(m).into_bytes()),
    );
}

/// An installation of `installed` whose bucket for `version` is `bucket`.
fn installation(
    server: &TestServer,
    installed: &str,
    version: &str,
    bucket: u8,
) -> (tempfile::TempDir, Updater) {
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(server, tmp.path(), installed);
    set_seed(&u.dir, &seed_with_bucket(version, bucket));
    (tmp, u)
}

fn offered(o: &Outcome) -> Option<&str> {
    match o {
        Outcome::Available(m) => Some(m.version.as_str()),
        Outcome::UpToDate => None,
    }
}

fn manifest_requests(server: &TestServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| r.path.ends_with("update-manifest.json"))
        .count()
}

#[test]
fn scenario_app_updates_manifest_without_a_rollout_reaches_everyone() {
    let server = TestServer::start();
    server.set_date(Some(START));
    serve(&server, &plain("0.5.1"));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 99);
    let o = u.check_with(START, SCHEDULED).expect("check");
    assert_eq!(offered(&o), Some("0.5.1"));
}

#[test]
fn scenario_app_updates_malformed_rollout_rejected() {
    let server = TestServer::start();
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    // An earlier, good offer.
    serve(&server, &plain("0.5.1"));
    assert_eq!(offered(&u.check().expect("check")), Some("0.5.1"));
    let cases: [(&str, &[(u32, u8)]); 6] = [
        ("a percentage of 140", &[(0, 5), (48, 140)]),
        ("steps out of time order", &[(0, 5), (48, 25), (24, 50)]),
        ("a falling percentage", &[(0, 50), (48, 25)]),
        ("no step at hour 0", &[(1, 5), (48, 25)]),
        ("no step at all", &[]),
        (
            "nine steps",
            &[
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 4),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 8),
                (8, 9),
            ],
        ),
    ];
    for (what, steps) in cases {
        serve(&server, &with_rollout(plain("0.5.2"), START, steps));
        let e = u.check().expect_err(what);
        assert!(
            e.to_string()
                .starts_with("the update manifest cannot be read"),
            "{what}: {e}"
        );
        let s = UpdateState::load(&u.dir);
        assert_eq!(
            s.available.as_ref().map(|m| m.version.as_str()),
            Some("0.5.1"),
            "{what}: the earlier offer is unchanged"
        );
        assert_eq!(s.highest_accepted.as_deref(), Some("0.5.1"), "{what}");
    }
    // A start that is not a time, and a withdrawn entry that is not a version, fail the same way.
    let mut m = ramp("0.5.2");
    m.rollout.as_mut().expect("rollout").start = "tomorrow".into();
    serve(&server, &m);
    assert!(u.check().is_err());
    let mut m = plain("0.5.2");
    m.withdrawn = vec!["not-a-version".into()];
    serve(&server, &m);
    assert!(u.check().is_err());
}

#[test]
fn scenario_app_updates_installation_outside_the_first_step_waits() {
    let server = TestServer::start();
    serve(&server, &ramp("0.5.1"));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    server.set_date(Some(START + H));
    let o = u.check_with(START + H, SCHEDULED).expect("check");
    assert_eq!(offered(&o), None, "5% in force and a bucket of 40");
    let s = UpdateState::load(&u.dir);
    assert!(s.available.is_none() && s.ready.is_none());
    assert_eq!(
        s.last_check.expect("recorded").message,
        "PhotoSquirrel 0.5.1 is rolling out; Check for updates gets it now"
    );
    // Nothing but the manifest was requested.
    assert_eq!(server.requests().len(), 1);
    server.set_date(Some(START + 121 * H));
    let o = u.check_with(START + 121 * H, SCHEDULED).expect("check");
    assert_eq!(offered(&o), Some("0.5.1"));
}

#[test]
fn scenario_app_updates_installation_inside_the_first_step_is_offered_at_once() {
    let server = TestServer::start();
    serve(&server, &ramp("0.5.1"));
    server.set_date(Some(START + H));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 3);
    let o = u.check_with(START + H, SCHEDULED).expect("check");
    assert_eq!(offered(&o), Some("0.5.1"));
    assert!(UpdateState::load(&u.dir).available.is_some());
    // The exact edge: a bucket of 4 is inside 5%, a bucket of 5 is not.
    let (_t4, u4) = installation(&server, "0.5.0", "0.5.1", 4);
    assert!(u4.check_with(START + H, SCHEDULED).expect("c").eq(&o));
    let (_t5, u5) = installation(&server, "0.5.0", "0.5.1", 5);
    assert_eq!(
        offered(&u5.check_with(START + H, SCHEDULED).expect("c")),
        None
    );
}

#[test]
fn scenario_app_updates_clock_set_ahead_gets_nothing_early() {
    let server = TestServer::start();
    serve(&server, &ramp("0.5.1"));
    // The response says 1 h after the start; the computer says 30 days later.
    server.set_date(Some(START + H));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    let o = u.check_with(START + 30 * 24 * H, SCHEDULED).expect("check");
    assert_eq!(offered(&o), None);
}

#[test]
fn scenario_app_updates_response_without_a_date() {
    let server = TestServer::start();
    serve(&server, &ramp("0.5.1"));
    server.set_date(None);
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    // The clock is 30 days ahead of the rollout's start; the installation first saw the version just now.
    let first = START + 30 * 24 * H;
    assert_eq!(
        offered(&u.check_with(first + H, SCHEDULED).expect("check")),
        None
    );
    // Time since the first sighting counts, whatever the clock's error: 120 h later it is 100%. (The first
    // check above recorded the sighting at first + 1 h.)
    assert_eq!(
        offered(&u.check_with(first + 119 * H, SCHEDULED).expect("check")),
        None,
        "118 h after the first sighting"
    );
    assert_eq!(
        offered(&u.check_with(first + H + 120 * H, SCHEDULED).expect("check")),
        Some("0.5.1"),
        "120 h after the first sighting"
    );
}

#[test]
fn scenario_app_updates_manual_check_offers_a_version_outside_the_bucket() {
    let server = TestServer::start();
    serve(&server, &ramp("0.5.1"));
    server.set_date(Some(START + H));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    let o = u.check_with(START + H, MANUAL).expect("manual check");
    assert_eq!(offered(&o), Some("0.5.1"));
    assert_eq!(
        UpdateState::load(&u.dir).manual_choice.as_deref(),
        Some("0.5.1")
    );
    // A day later, 5% is still in force: the scheduled check keeps the offer.
    server.set_date(Some(START + 25 * H));
    let o = u.check_with(START + 25 * H, SCHEDULED).expect("scheduled");
    assert_eq!(offered(&o), Some("0.5.1"));
    assert!(UpdateState::load(&u.dir).available.is_some());
}

#[test]
fn scenario_app_updates_urgent_release_reaches_every_bucket() {
    let server = TestServer::start();
    let mut m = ramp("0.5.1");
    m.urgent = true;
    serve(&server, &m);
    server.set_date(Some(START + H));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 99);
    assert_eq!(
        offered(&u.check_with(START + H, SCHEDULED).expect("check")),
        Some("0.5.1")
    );
    // Unless it is paused.
    let mut paused = with_rollout(plain("0.5.1"), START, &[(0, 0)]);
    paused.urgent = true;
    paused.revision = 1;
    serve(&server, &paused);
    let (_tmp2, u2) = installation(&server, "0.5.0", "0.5.1", 99);
    assert_eq!(
        offered(&u2.check_with(START + H, SCHEDULED).expect("check")),
        None
    );
}

#[test]
fn scenario_app_updates_replayed_earlier_revision_ignored() {
    let server = TestServer::start();
    server.set_date(Some(START + H));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    // Revision 2: paused.
    let mut paused = with_rollout(plain("0.5.1"), START, &[(0, 0)]);
    paused.revision = 2;
    serve(&server, &paused);
    assert_eq!(
        offered(&u.check_with(START + H, MANUAL).expect("check")),
        None
    );
    assert_eq!(UpdateState::load(&u.dir).accepted_revision, 2);
    // A validly signed revision 1 that is at 100% is served afterwards.
    let mut replay = plain("0.5.1");
    replay.revision = 1;
    serve(&server, &replay);
    let o = u.check_with(START + 2 * H, MANUAL).expect("check");
    assert_eq!(offered(&o), None);
    let s = UpdateState::load(&u.dir);
    assert_eq!(s.accepted_revision, 2, "the stored revision is unchanged");
    assert!(s.available.is_none());
    assert_eq!(s.last_check.expect("recorded").message, "up to date");
}

#[test]
fn scenario_app_updates_higher_revision_widens_the_ramp() {
    let server = TestServer::start();
    server.set_date(Some(START + H));
    serve(&server, &ramp("0.5.1"));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    assert_eq!(
        offered(&u.check_with(START + H, SCHEDULED).expect("check")),
        None
    );
    let mut wide = with_rollout(plain("0.5.1"), START, &[(0, 100)]);
    wide.revision = 1;
    serve(&server, &wide);
    let o = u.check_with(START + 25 * H, SCHEDULED).expect("check");
    assert_eq!(offered(&o), Some("0.5.1"));
    assert_eq!(UpdateState::load(&u.dir).accepted_revision, 1);
}

#[test]
fn a_higher_version_resets_the_accepted_revision() {
    let server = TestServer::start();
    server.set_date(Some(START));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    let mut m = plain("0.5.1");
    m.revision = 7;
    serve(&server, &m);
    u.check_with(START, SCHEDULED).expect("check");
    assert_eq!(UpdateState::load(&u.dir).accepted_revision, 7);
    serve(&server, &plain("0.5.2"));
    u.check_with(START + H, SCHEDULED).expect("check");
    let s = UpdateState::load(&u.dir);
    assert_eq!(s.highest_accepted.as_deref(), Some("0.5.2"));
    assert_eq!(s.accepted_revision, 0);
}

#[test]
fn a_rollout_edited_after_signing_is_rejected() {
    let server = TestServer::start();
    let m = ramp("0.5.1");
    // Widen the ramp in the signed text, keeping the signature: it must not verify.
    let env = envelope(&m);
    let widened = env.replace("\\\"percent\\\": 5", "\\\"percent\\\": 100");
    assert_ne!(env, widened, "the text was edited");
    server.route("/update-manifest.json", Route::Body(widened.into_bytes()));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    server.set_date(Some(START + H));
    let e = u.check_with(START + H, SCHEDULED).expect_err("rejected");
    assert_eq!(e.to_string(), "update manifest signature is not valid");
}

/// An installation's folder as a map of file name to contents, to prove nothing in it changed.
fn tree(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| {
            let e = e.expect("entry");
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap_or_default(),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn scenario_app_updates_withdrawal_drops_a_staged_update() {
    let server = TestServer::start();
    server.set_date(Some(START));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    // 0.5.1 is offered and its payload staged.
    serve(&server, &plain("0.5.1"));
    assert_eq!(offered(&u.check().expect("check")), Some("0.5.1")); // scheduled, stable
    let staged = tmp.path().join("ready-0.5.1");
    std::fs::write(&staged, b"the package").expect("staged file");
    let mut s = UpdateState::load(&u.dir);
    s.ready = Some(crate::state::Ready {
        version: "0.5.1".into(),
        kind: "appimage".into(),
        file: staged.clone(),
        sha256: "0".repeat(64),
        size: 11,
    });
    s.install_on_quit = true;
    s.save(&u.dir).expect("save");
    // Latest is now the 0.5.0 manifest at revision 1, which lists 0.5.1 as withdrawn.
    let mut fallback = plain("0.5.0");
    fallback.revision = 1;
    fallback.withdrawn = vec!["0.5.1".into()];
    serve(&server, &fallback);
    assert_eq!(
        offered(&u.check_with(START + H, MANUAL).expect("check")),
        None
    );
    let s = UpdateState::load(&u.dir);
    assert!(s.available.is_none() && s.ready.is_none() && !s.install_on_quit);
    assert!(!staged.exists(), "the staged file is removed");
    assert_eq!(s.withdrawn, vec!["0.5.1".to_owned()]);
    // A manual check does not offer it, even when the manifest for it is served again at 100%.
    serve(&server, &plain("0.5.1"));
    assert_eq!(
        offered(&u.check_with(START + 2 * H, MANUAL).expect("check")),
        None
    );
    // 0.5.2, once published, is offered.
    serve(&server, &plain("0.5.2"));
    assert_eq!(
        offered(&u.check_with(START + 3 * H, SCHEDULED).expect("check")),
        Some("0.5.2")
    );
}

#[test]
fn scenario_app_updates_withdrawal_never_downgrades() {
    let server = TestServer::start();
    server.set_date(Some(START));
    let tmp = tempfile::tempdir().expect("tmp");
    let installation_dir = tempfile::tempdir().expect("installation");
    std::fs::write(
        installation_dir.path().join("photosquirrel"),
        b"0.5.1 binary",
    )
    .expect("write");
    std::fs::write(
        installation_dir.path().join("photosquirrel-cli"),
        b"0.5.1 cli",
    )
    .expect("write");
    let before = tree(installation_dir.path());
    let u = crate::testing::updater(&server, tmp.path(), "0.5.1");
    let mut m = plain("0.5.1");
    m.revision = 1;
    m.withdrawn = vec!["0.5.1".into()];
    serve(&server, &m);
    assert_eq!(offered(&u.check_with(START, MANUAL).expect("check")), None);
    assert_eq!(tree(installation_dir.path()), before);
    assert!(UpdateState::load(&u.dir).is_withdrawn("0.5.1"));
    // The list is also honoured from an older manifest than the newest accepted one.
    let mut old = plain("0.5.0");
    old.withdrawn = vec!["0.5.2".into()];
    serve(&server, &old);
    u.check_with(START + H, MANUAL).expect("check");
    assert!(UpdateState::load(&u.dir).is_withdrawn("0.5.2"));
    assert_eq!(tree(installation_dir.path()), before);
}

#[test]
fn scenario_app_updates_paused_rollout_is_offered_to_nobody() {
    let server = TestServer::start();
    server.set_date(Some(START + H));
    let paused = with_rollout(plain("0.5.1"), START, &[(0, 0)]);
    serve(&server, &paused);
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 0);
    // Not a manual check, not when urgent, not on beta.
    for options in [SCHEDULED, MANUAL, BETA] {
        serve_beta(&server, &paused);
        assert_eq!(
            offered(&u.check_with(START + H, options).expect("check")),
            None
        );
    }
    let mut urgent = paused.clone();
    urgent.urgent = true;
    urgent.revision = 1;
    serve(&server, &urgent);
    assert_eq!(
        offered(&u.check_with(START + H, SCHEDULED).expect("check")),
        None
    );
    let s = UpdateState::load(&u.dir);
    assert_eq!(
        s.last_check.expect("recorded").message,
        "PhotoSquirrel 0.5.1 is paused by its publisher"
    );
    assert!(s.rollout_note.is_some_and(|n| n.paused));
}

#[test]
fn a_pause_holds_an_offer_and_a_later_revision_releases_it() {
    let server = TestServer::start();
    server.set_date(Some(START + H));
    serve(&server, &plain("0.5.1"));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    assert_eq!(offered(&u.check().expect("check")), Some("0.5.1"));
    let mut paused = with_rollout(plain("0.5.1"), START, &[(0, 0)]);
    paused.revision = 1;
    serve(&server, &paused);
    u.check_with(START + 2 * H, SCHEDULED).expect("check");
    let s = UpdateState::load(&u.dir);
    assert_eq!(s.held.as_deref(), Some("0.5.1"));
    assert!(s.available.is_some(), "the offer is kept, not dropped");
    let mut resumed = with_rollout(plain("0.5.1"), START, &[(0, 100)]);
    resumed.revision = 2;
    serve(&server, &resumed);
    assert_eq!(
        offered(&u.check_with(START + 3 * H, SCHEDULED).expect("check")),
        Some("0.5.1")
    );
    assert!(UpdateState::load(&u.dir).held.is_none());
}

#[test]
fn scenario_app_updates_stable_channel_never_requests_the_beta_address() {
    let server = TestServer::start();
    serve(&server, &plain("0.5.0"));
    serve_beta(&server, &plain("0.5.1"));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    // 48 hours of app time: a check each day.
    for day in 0..3 {
        u.check_with(START + day * 24 * H, SCHEDULED)
            .expect("check");
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert!(
        requests.iter().all(|r| r.path == "/update-manifest.json"),
        "{requests:?}"
    );
}

#[test]
fn scenario_app_updates_dark_release_reaches_beta_only() {
    let server = TestServer::start();
    server.set_date(Some(START + H));
    // The stable address still says 0.5.0; the beta address holds the dark 0.5.1 at 5%.
    serve(&server, &plain("0.5.0"));
    serve_beta(&server, &ramp("0.5.1"));
    let (_t1, beta) = installation(&server, "0.5.0", "0.5.1", 99);
    let (_t2, stable) = installation(&server, "0.5.0", "0.5.1", 99);
    assert_eq!(
        offered(&beta.check_with(START + H, BETA).expect("beta check")),
        Some("0.5.1")
    );
    assert_eq!(
        offered(
            &stable
                .check_with(START + H, SCHEDULED)
                .expect("stable check")
        ),
        None
    );
}

#[test]
fn scenario_app_updates_beta_channel_accepts_a_release_candidate() {
    let server = TestServer::start();
    serve(&server, &plain("0.5.0"));
    serve_beta(&server, &plain("0.6.0-rc.1"));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    assert_eq!(
        offered(&u.check_with(START, BETA).expect("check")),
        Some("0.6.0-rc.1")
    );
    // A stable installation of 0.5.0 is not offered it, even from the beta address's text.
    serve(&server, &plain("0.6.0-rc.1"));
    let tmp = tempfile::tempdir().expect("tmp");
    let stable = crate::testing::updater(&server, tmp.path(), "0.5.0");
    assert_eq!(
        offered(&stable.check_with(START, SCHEDULED).expect("check")),
        None
    );
}

#[test]
fn scenario_app_updates_beta_address_unavailable() {
    let server = TestServer::start();
    serve(&server, &plain("0.5.1"));
    // No route for the beta address: the server answers 404.
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    let o = u.check_with(START, BETA).expect("the check still succeeds");
    assert_eq!(offered(&o), Some("0.5.1"));
    let s = UpdateState::load(&u.dir);
    assert!(s.last_check.as_ref().is_some_and(|c| c.ok));
    assert!(
        s.beta_failure.as_deref().is_some_and(|m| m.contains("404")),
        "{:?}",
        s.beta_failure
    );
    // When the address answers again the note goes away.
    serve_beta(&server, &plain("0.5.1"));
    u.check_with(START + 24 * H, BETA).expect("check");
    assert!(UpdateState::load(&u.dir).beta_failure.is_none());
}

#[test]
fn scenario_app_updates_beta_check_carries_no_identifiers() {
    let server = TestServer::start();
    serve(&server, &plain("0.5.0"));
    serve_beta(&server, &ramp("0.5.1"));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 7);
    u.check_with(START, BETA).expect("check");
    let requests = server.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let seed = UpdateState::load(&u.dir).rollout_seed.expect("seed");
    for r in &requests {
        assert!(r.path.ends_with("update-manifest.json"), "{}", r.path);
        assert!(r.query.is_none(), "no query string");
        for (name, value) in &r.headers {
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(&name.as_str()),
                "unexpected header {name}"
            );
            assert!(name != "cookie");
            for secret in [&seed, "beta", "bucket", "channel", "0.5.0"] {
                assert!(
                    !value.contains(secret),
                    "header {name} carries {secret}: {value}"
                );
            }
        }
        assert_eq!(r.header("user-agent"), Some("PhotoSquirrel"));
    }
    // The two requests have the same headers: the beta one differs in its address alone.
    assert_eq!(requests[0].headers, requests[1].headers);
}

#[test]
fn scenario_app_updates_rollout_adds_nothing_to_a_request() {
    let server = TestServer::start();
    server.set_date(Some(START + H));
    serve(&server, &ramp("0.5.1"));
    // Two installations with different seeds check the same server.
    let (_t1, a) = installation(&server, "0.5.0", "0.5.1", 3);
    let (_t2, b) = installation(&server, "0.5.0", "0.5.1", 88);
    let (sa, sb) = (
        UpdateState::load(&a.dir).rollout_seed.expect("seed"),
        UpdateState::load(&b.dir).rollout_seed.expect("seed"),
    );
    assert_ne!(sa, sb);
    a.check_with(START + H, SCHEDULED).expect("check");
    b.check_with(START + H, SCHEDULED).expect("check");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    let key = |r: &crate::testing::Recorded| (r.path.clone(), r.query.clone(), r.headers.clone());
    assert_eq!(key(&requests[0]), key(&requests[1]), "byte for byte");
    // Neither seed nor bucket appears in a request, the update history, or a log line (there is none).
    for secret in [&sa, &sb] {
        assert!(!format!("{requests:?}").contains(secret.as_str()));
        for dir in [&a.dir, &b.dir] {
            assert!(!format!("{:?}", crate::history::read(dir)).contains(secret.as_str()));
        }
    }
}

#[test]
fn scenario_app_updates_beta_channel_keeps_the_signature_and_version_rules() {
    let server = TestServer::start();
    server.set_date(Some(START));
    serve(&server, &plain("0.5.0"));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    // A manifest signed by a key that is not built in.
    let foreign = TestSigner::generate().envelope(&plain("0.5.1"));
    server.route(
        "/beta/update-manifest.json",
        Route::Body(foreign.into_bytes()),
    );
    let e = u.check_with(START, BETA).expect_err("refused");
    assert_eq!(e.to_string(), "update manifest signature is not valid");
    // A validly signed, urgent manifest for a version older than the installed one, at 100%.
    let mut older = with_rollout(plain("0.4.0"), START, &[(0, 100)]);
    older.urgent = true;
    serve_beta(&server, &older);
    assert_eq!(
        offered(&u.check_with(START + H, BETA).expect("check")),
        None
    );
    // Nothing was downloaded: only manifests were requested.
    assert!(
        server
            .requests()
            .iter()
            .all(|r| r.path.ends_with("update-manifest.json"))
    );
    assert_eq!(
        UpdateState::load(&u.dir)
            .last_check
            .expect("recorded")
            .message,
        "up to date"
    );
    assert_eq!(manifest_requests(&server), 4);
}

#[test]
fn the_greater_version_then_revision_of_two_manifests_wins() {
    let server = TestServer::start();
    server.set_date(Some(START));
    serve(&server, &plain("0.5.1"));
    serve_beta(&server, &plain("0.5.2"));
    let tmp = tempfile::tempdir().expect("tmp");
    let u = crate::testing::updater(&server, tmp.path(), "0.5.0");
    assert_eq!(
        offered(&u.check_with(START, BETA).expect("check")),
        Some("0.5.2")
    );
}

/// M2 (gate review): the replay floor is not lowered. A copy that saw the bad 0.5.2 while it was latest holds the
/// floor at it, so the fallback 0.5.1 (older than the floor, newer than what is installed) is not offered to it;
/// a copy that never saw 0.5.2 is offered the fallback.
#[test]
fn scenario_app_updates_withdrawal_leaves_a_copy_that_saw_the_bad_version_where_it_is() {
    let server = TestServer::start();
    server.set_date(Some(START));
    // The bad 0.5.2 was latest: the copy checked and holds the floor at 0.5.2.
    serve(&server, &plain("0.5.2"));
    let seen = tempfile::tempdir().expect("tmp");
    let saw = crate::testing::updater(&server, seen.path(), "0.5.0");
    assert_eq!(
        offered(&saw.check_with(START, SCHEDULED).expect("check")),
        Some("0.5.2")
    );
    // Withdrawn: the latest release is 0.5.1 again, listing 0.5.2.
    let mut fallback = plain("0.5.1");
    fallback.revision = 1;
    fallback.withdrawn = vec!["0.5.2".into()];
    serve(&server, &fallback);
    assert_eq!(
        offered(&saw.check_with(START + H, MANUAL).expect("check")),
        None
    );
    let s = UpdateState::load(&saw.dir);
    assert!(s.available.is_none(), "the bad offer is dropped");
    assert_eq!(
        s.highest_accepted.as_deref(),
        Some("0.5.2"),
        "the floor stays"
    );
    // A copy that never saw the bad version is offered the fallback.
    let fresh = tempfile::tempdir().expect("tmp");
    let never = crate::testing::updater(&server, fresh.path(), "0.5.0");
    assert_eq!(
        offered(&never.check_with(START + H, SCHEDULED).expect("check")),
        Some("0.5.1")
    );
    // A beta user who saw 0.6.0-rc.1 and goes back to stable is not offered a stable version below it.
    serve(&server, &plain("0.5.9"));
    serve_beta(&server, &plain("0.6.0-rc.1"));
    let beta_dir = tempfile::tempdir().expect("tmp");
    let beta = crate::testing::updater(&server, beta_dir.path(), "0.5.0");
    assert_eq!(
        offered(&beta.check_with(START, BETA).expect("check")),
        Some("0.6.0-rc.1")
    );
    assert_eq!(
        offered(&beta.check_with(START + H, SCHEDULED).expect("stable")),
        None
    );
}

/// L2: a manifest whose first step is 0% and whose ramp follows, at a time that cannot be told, is rolling out,
/// not "paused by its publisher"; a real pause (one 0% step) still reads as one.
#[test]
fn scenario_app_updates_unknown_time_does_not_read_as_a_pause() {
    let server = TestServer::start();
    server.set_date(None);
    let delayed = with_rollout(plain("0.5.1"), START, &[(0, 0), (48, 50), (120, 100)]);
    serve(&server, &delayed);
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    // A first sighting of a newer version only: this version's own time cannot be told.
    let mut state = UpdateState::load(&u.dir);
    state.first_seen = Some(crate::state::FirstSeen {
        version: "0.5.9".into(),
        at: START,
    });
    state.save(&u.dir).expect("save");
    assert_eq!(
        offered(&u.check_with(START, SCHEDULED).expect("check")),
        None
    );
    let s = UpdateState::load(&u.dir);
    assert!(s.rollout_note.is_some_and(|n| !n.paused));
    assert_eq!(
        s.last_check.expect("recorded").message,
        "PhotoSquirrel 0.5.1 is rolling out; Check for updates gets it now"
    );
    // The same without a date for a real pause, which is one 0% step, is a pause.
    serve(&server, &with_rollout(plain("0.5.1"), START, &[(0, 0)]));
    let (_t2, u2) = installation(&server, "0.5.0", "0.5.1", 40);
    u2.check_with(START, SCHEDULED).expect("check");
    assert!(
        UpdateState::load(&u2.dir)
            .rollout_note
            .is_some_and(|n| n.paused)
    );
}

/// L3: a response `Date` more than a day from the computer's clock is ignored, and the time since the first
/// sighting counts instead.
#[test]
fn scenario_app_updates_date_far_from_the_clock_is_ignored() {
    let server = TestServer::start();
    // The rollout started 30 days ago; the response's date says so, but the computer's clock says it is "now".
    let now = START + 30 * 24 * H;
    serve(&server, &ramp("0.5.1"));
    server.set_date(Some(START + 1_000 * H));
    let (_tmp, u) = installation(&server, "0.5.0", "0.5.1", 40);
    // Going by that date alone the ramp would be at 100%; the clock disagrees, so only the first sighting counts.
    assert_eq!(offered(&u.check_with(now, SCHEDULED).expect("check")), None);
    // 121 h after the first sighting the ramp has finished, by the same rule.
    assert_eq!(
        offered(&u.check_with(now + 121 * H, SCHEDULED).expect("check")),
        Some("0.5.1")
    );
    // A date within a day of the clock is used as it is.
    let (_t2, u2) = installation(&server, "0.5.0", "0.5.1", 40);
    server.set_date(Some(START + 121 * H));
    assert_eq!(
        offered(
            &u2.check_with(START + 121 * H + 3_600, SCHEDULED)
                .expect("check")
        ),
        Some("0.5.1")
    );
}

/// L7: only a staged file under the update folder is ever removed; a state naming another path leaves it alone.
#[test]
fn only_a_file_under_the_update_folder_is_discarded() {
    let tmp = tempfile::tempdir().expect("tmp");
    let dir = crate::UpdateDir::at(tmp.path().join("updates"));
    std::fs::create_dir_all(dir.root().join("ready/0.5.1")).expect("dirs");
    let staged = dir.root().join("ready/0.5.1/PhotoSquirrel.AppImage");
    std::fs::write(&staged, b"staged").expect("staged");
    let user_file = tmp.path().join("IMG_0001.jpg");
    std::fs::write(&user_file, b"a photo").expect("photo");
    let sneaky = dir.root().join("ready/../../IMG_0001.jpg");
    assert!(!crate::download::discard_staged(&dir, &user_file));
    assert!(!crate::download::discard_staged(&dir, &sneaky));
    assert!(
        user_file.is_file(),
        "a path outside the folder is never removed"
    );
    // Through a withdrawn list too: a state whose staged file is a user's file keeps it.
    let mut state = UpdateState {
        ready: Some(crate::state::Ready {
            version: "0.5.1".into(),
            kind: "appimage".into(),
            file: user_file.clone(),
            sha256: "0".repeat(64),
            size: 1,
        }),
        withdrawn: vec!["0.5.1".into()],
        ..Default::default()
    };
    assert!(state.drop_withdrawn(&dir));
    assert!(state.ready.is_none() && user_file.is_file());
    // The real staged file goes, and a file that is already gone is fine.
    assert!(crate::download::discard_staged(&dir, &staged));
    assert!(!staged.exists());
    assert!(crate::download::discard_staged(&dir, &staged));
}
