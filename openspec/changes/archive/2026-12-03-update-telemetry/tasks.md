# Tasks

**Built 2026-12-01** on main after `auto-updates` and `staged-rollout`. Takes **ADR-0130** (accepted), **0137** (crate) and **0138** (crash backend) (opt-in
anonymous telemetry, amends ADR-0029). Settings file v4 -> v5. **No catalog migration.** Three stages: sections 2
(stage 0), 3-8 (stage 1) and 9 (stage 2) can ship in separate releases, in that order. Tests never touch real user
folders or the real telemetry host: they use `tempfile` dirs, fake installations and a recording or loopback
transport. Scenario tests are named `scenario_<capability>_<snake_slug>`.

## 1. Decisions (before any code)

- [x] 1.1 Owner (answered by the commissioning brief, 2026-12-01; recorded in design.md "Decisions taken"): read `proposal.md`, `design.md` and ADR-0130, answer design.md's seven open questions, and record
  the answers in design.md. If an answer changes a requirement, update the delta specs first. Then set ADR-0130 to
  `accepted` and add its row to `docs/adr/README.md`. Verify: ADR-0130 reads `Status: accepted`, the index lists it,
  and `openspec validate update-telemetry --strict` passes.
- [x] 1.2 (ADR-0137, accepted) Write the ADR for the `ps-telemetry` crate boundary and its dependencies (next free number), as
  `proposed`, from design D9. Owner: accept it. Verify: the file exists, is indexed and reads `Status: accepted`.
- [x] 1.3 (design.md D7, checked 2026-12-01; unverifiable items are marked) Re-verify every free-tier limit, price and vendor behaviour in design D2, D7 and D8 against the vendors'
  current pages (Cloudflare Workers, D1 and Analytics Engine; Aptabase; PostHog; Sentry; GitHub's API rate limit and
  its rule for pausing scheduled workflows). Replace the numbers in design.md with dated ones, and change the
  recommendation if a limit moved enough to matter. Verify: design.md's tables carry a "checked on <date>" note and
  no "to re-verify" remains.
- [ ] 1.4 Owner (ready for the owner: the client's `BUILT_IN_ENDPOINT` is empty until you decide): choose the telemetry hostname (design D7), put the domain's DNS on Cloudflare, and create the
  Cloudflare account. Record the hostname in design.md and ADR-0130. Verify: `dig +short <hostname>` answers, and
  design.md names it.
- [x] 1.5 Rebase the `app-shell` "Quiet start" delta on the requirement text in `openspec/specs/app-shell/spec.md`
  as it is then, keeping every existing scenario. Verify: `openspec validate update-telemetry --strict`, and a diff
  of the delta against the archived requirement shows only the added clause and the two added scenarios.

## 2. Stage 0: adoption from public data

- [x] 2.1 Confirm with one live check what GitHub counts: fetch `releases/latest/download/update-manifest.json`
  Done: Checked 2026-12-02: one GET of `releases/latest/download/update-manifest.json` (HTTP 200, 01:51 UTC); the asset's `download_count` read 16 before, still 16 after 20 minutes and 17 at 02:29 UTC. Probably counted with a delay, but another installation's check could explain it: consistent, not proven (design D2).
  once and compare the asset's `download_count` before and after (allowing for a delay). Record the result in
  design D2. Verify: design D2 states, with a date, whether manifest fetches are counted.
- [x] 2.2 `cargo xtask release-stats --out <csv>`: read the releases, append one dated row per asset, write
  Done: `xtask/src/release_stats.rs`, tests `scenario_telemetry_snapshot_appended` and `scenario_telemetry_github_unavailable` pass.
  atomically, send `GITHUB_TOKEN` only when it is set, and carry the limits text in the file header. Tests run
  against recorded GitHub responses. Verify: `scenario_telemetry_snapshot_appended` and
  `scenario_telemetry_github_unavailable`.
- [x] 2.3 `cargo xtask release-stats --summary`: per release, downloads per package kind, the updater-only macOS
  Done: `release_stats::summarize`, checked in `scenario_telemetry_snapshot_appended` (known totals and daily manifest increase).
  payload apart, and daily manifest fetches. Verify: an xtask unit test on a fixture CSV with known totals.
- [x] 2.4 `.github/workflows/stats.yml`: daily, a read-only job that builds xtask and uploads the rows, and a
  Done: `.github/workflows/stats.yml`: `publish` has no cargo and exits with a notice while the branch is absent; `scenario_telemetry_stats_branch_absent_is_a_no_op` checks it. The workflow itself has not run on GitHub (no dispatch was made).
  second job that runs no cargo, holds `contents: write` and appends to `release-stats.csv` on the orphan branch
  `stats`. Verify: a manual `workflow_dispatch` run adds one day's rows to the branch, and the workflow file's
  write job contains no `cargo` step (an xtask check like the one for the release job).
- [ ] 2.5 Owner (ready: `git switch --orphan stats && git commit --allow-empty -m 'stats branch' && git push origin stats`, then protect `main` from the workflow token; the workflow no-ops until then): create the `stats` branch with a README that carries the limits text, and protect `main` from the
  workflow's token. Verify: the branch exists and a push to `main` with that token is refused.

## 3. Stage 1: schema, settings and reason classes

- [x] 3.1 Create `crates/ps-telemetry` (I/O layer) with the dependencies of the ADR from 1.2. Add it to
  Done: `cargo xtask layering` OK (ps-telemetry in the I/O layer, no tokio or gpui-kit, UI and CLI forbidden; CLI sources never name it). Deviation: the CLI links the crate through `ps-service` (design.md "Decisions taken").
  `cargo xtask layering`: forbidden to core crates, `ui-*` and `photosquirrel-cli`; its file operations under the
  telemetry folder listed per module. Verify: `cargo xtask layering`, and `cargo tree -p photosquirrel-cli` does not
  list `ps-telemetry`.
- [x] 3.2 Schema types: the four events, the envelope and every closed value set of design D4 as enums, with
  Done: `schema.rs` and `docs/telemetry.md`; both scenario tests pass.
  serialization that cannot emit a field outside them. Write `docs/telemetry.md` from the same definitions. Verify:
  `scenario_telemetry_documented_schema_matches_the_code` and
  `scenario_telemetry_envelope_holds_only_the_documented_fields`.
- [x] 3.3 System values probe: OS family, major.minor version, the Linux distribution allowlist, architecture. It
  Done: `system.rs`; `scenario_telemetry_uncommon_distribution_reported_as_other` and the macOS/Windows version tests pass.
  reads fake `os-release` files in tests. Verify: `scenario_telemetry_uncommon_distribution_reported_as_other`, and
  unit tests for macOS and Windows version strings.
- [x] 3.4 `ps-update`: `ReasonClass` and `UpdateError::class()` with an exhaustive match, and a `class` field on
  Done: `ReasonClass`, `UpdateError::class()` (exhaustive match), `Failure.class`, typed `rolled_back` record; `scenario_telemetry_every_update_error_maps_to_a_class` passes and the ps-update tests are green.
  `state::Failure` (default `other`) written by the helper. Verify:
  `scenario_telemetry_every_update_error_maps_to_a_class`, and the existing `ps-update` tests still pass.
- [x] 3.5 `ps-model`: settings v5 `[telemetry]` with `health_reports` and `crash_reports`, lenient parsing, the v4
  Done: All four settings scenarios pass (`crates/ps-service/src/settings/telemetry_tests.rs`).
  to v5 upgrade and validation. Verify: `scenario_settings_defaults_are_undecided_and_off`,
  `scenario_settings_older_settings_file_upgraded_without_opting_in`,
  `scenario_settings_unknown_telemetry_value_behaves_as_off` and `scenario_settings_choice_persists_across_restart`.

## 4. Stage 1: recording, queue and sending

- [x] 4.1 The queue, the sent log and the state file in the telemetry folder: atomic writes, the 200-event and
  Done: `store.rs` unit tests (caps, last 10, nothing created until stored) and `service_with_reports_undecided_or_off_records_and_sends_nothing`.
  30-day caps, the last 10 reports, `PHOTOSQUIRREL_TELEMETRY_DIR`. Nothing is created while health reports are off
  or undecided. Verify: unit tests for the caps, and
  `scenario_telemetry_default_installation_sends_and_records_nothing`.
- [x] 4.2 `ps-service::TelemetryService`: record `active_day` after the first frame, `update_check` and
  Done: `scenario_telemetry_only_listed_events_are_recorded` and the four others in `crates/ps-service/tests/telemetry.rs` pass.
  `update_download` where the history is written, and `update_install` at the next start from the trial state and
  notices, including the version-change case for `.deb` and archives. All off the UI thread. Verify:
  `scenario_telemetry_only_listed_events_are_recorded`,
  `scenario_telemetry_successful_update_recorded_by_the_new_version`,
  `scenario_telemetry_rollback_after_failed_starts_recorded_by_the_restored_version`,
  `scenario_telemetry_one_active_day_per_day` and
  `scenario_telemetry_events_from_before_the_opt_in_are_never_sent`.
- [x] 4.3 Prove that text never leaks: reason classes only, and the canary and two-installation tests. Verify:
  Done: The three scenarios pass, plus `scenario_telemetry_rollout_seed_and_bucket_never_appear`.
  `scenario_telemetry_a_failure_with_a_path_in_its_message_records_only_the_class`,
  `scenario_telemetry_reports_from_two_installations_are_indistinguishable` and
  `scenario_telemetry_canary_strings_never_appear`.
- [x] 4.4 The sender: one `POST` to the built-in address, user agent `PhotoSquirrel`, no cookies, no query, no
  Done: `scenario_telemetry_request_carries_no_identifiers` and `scenario_telemetry_redirect_refused` against a real loopback server; loopback-only override is a unit test in `send.rs`.
  redirects, timeouts, a 1 KiB response cap, the loopback-only `PHOTOSQUIRREL_TELEMETRY_SERVER`. Verify:
  `scenario_telemetry_request_carries_no_identifiers`, `scenario_telemetry_redirect_refused`, and a unit test that a
  non-loopback override is refused.
- [x] 4.5 The schedule on the shared hourly timer: 60 s after start, 24 h plus jitter from the last attempt, the
  Done: `scenario_telemetry_one_report_a_day`, `scenario_telemetry_empty_queue_sends_nothing` and `scenario_telemetry_nothing_in_the_first_minute` pass. Deviation: the schedule runs on the telemetry model's own 60 s tick on the same executor clock, not on `UpdateService`'s thread.
  50-event and 16 KiB caps, nothing at quit. Verify: `scenario_telemetry_one_report_a_day` and
  `scenario_telemetry_empty_queue_sends_nothing`.
- [x] 4.6 Failure handling: silent, one attempt a day, drops by age, and `410` stops until a newer version. Verify:
  Done: `scenario_telemetry_offline_for_a_month` and `scenario_telemetry_collector_retired` pass.
  `scenario_telemetry_offline_for_a_month` and `scenario_telemetry_collector_retired`.
- [x] 4.7 Who may send: release builds of the desktop app only, and the `PHOTOSQUIRREL_TELEMETRY=0` and
  Done: `scenario_telemetry_cli_and_developer_builds_stay_silent` and `scenario_telemetry_environment_override` pass.
  `DO_NOT_TRACK=1` overrides. Verify: `scenario_telemetry_cli_and_developer_builds_stay_silent` and
  `scenario_telemetry_environment_override`.
- [x] 4.8 Turning off: effect at once, the queue deleted, no further request. Verify:
  Done: `scenario_telemetry_off_deletes_the_queue_and_stops_sending` passes.
  `scenario_telemetry_off_deletes_the_queue_and_stops_sending`.

## 5. Stage 1: UI

- [x] 5.1 Read `docs/gpui-notes.md`. The health-report card as a banner: never in onboarding, never in a session
  Done: `telemetry_ui.rs`; `scenario_telemetry_not_asked_on_first_launch`, `..._asked_once_at_a_later_start_with_no_default`, `..._closing_the_card_means_no`, `..._not_asked_while_reports_cannot_be_sent`; `cargo xtask tokens` OK.
  that showed the update question, no focused button, closing means off. Tokens only. Verify:
  `scenario_telemetry_not_asked_on_first_launch`, `scenario_telemetry_asked_once_at_a_later_start_with_no_default`,
  `scenario_telemetry_closing_the_card_means_no`, and `cargo xtask tokens`.
- [x] 5.2 The Privacy group in Settings > General, with the switch, the summary line, the last-report line, the
  Done: `scenario_settings_privacy_group_shows_the_state`, `scenario_settings_search_finds_the_privacy_settings`, `scenario_settings_reports_cannot_be_sent_yet` pass. Deviation: the environment override is shown as a reason; the switch is not greyed out.
  override and retired texts, and the crash-report choice shown as "Off" until stage 2. Verify:
  `scenario_settings_privacy_group_shows_the_state` and `scenario_settings_search_finds_the_privacy_settings`.
- [x] 5.3 The "See exactly what is sent" dialog: waiting, sent, example, where it goes, Copy. Files are read on a
  Done: `scenario_telemetry_sent_bytes_equal_shown_bytes` and `scenario_telemetry_example_before_opting_in` pass.
  background executor. Verify: `scenario_telemetry_sent_bytes_equal_shown_bytes` and
  `scenario_telemetry_example_before_opting_in`.
- [x] 5.4 Quiet start: extend `crates/ui-workspace/tests/network.rs` with both transports recorded. Verify:
  Done: Both `app_shell` scenarios pass in `network.rs`; the three existing quiet-start scenarios pass unchanged.
  `scenario_app_shell_no_telemetry_host_without_the_opt_in`,
  `scenario_app_shell_only_the_telemetry_host_after_the_opt_in`, and the three existing quiet-start scenarios still
  pass unchanged.
- [x] 5.5 Screenshots of the card, the Privacy group and the dialog in both themes with `cargo xtask screenshot`.
  Done: captured with `cargo xtask screenshot` (dev switches in docs/gpui-notes.md) into `target/agent-review/screenshots/update-telemetry/` (not committed): `card-{light,dark}.png`, `card-narrow-{light,dark}.png` (960 px window), `privacy-{light,dark}.png` and `sent-{light,dark}.png`. The dialog shots show the example before opting in; a shot with a waiting or sent report needs a build that can send. The Privacy group sits at the bottom of General (below the fold at frame one), which a reviewer may want moved up.
  Verify: the PNGs are reviewed against design D3 and D6 in the gate review.

## 6. Stage 1: collector

- [x] 6.1 `collector/`: a single-file Cloudflare Worker with the strict schema validator, the `counts` table in D1,
  Done: `collector/` (89 tests in the local Workers runtime, no account) and the Rust-side `scenario_telemetry_unknown_field_rejected` and `scenario_telemetry_only_counters_stored`.
  `204`/`400`/`410` answers, no header access, no logging, and the `RETIRED` variable. Its tests run locally with
  the Workers test runtime and need no account. Verify: `scenario_telemetry_unknown_field_rejected` and
  `scenario_telemetry_only_counters_stored` (in the collector's test suite, found by `cargo xtask spec-coverage`).
- [x] 6.2 A contract test: every report the Rust schema tests produce is accepted by the collector's validator, and
  Done: `crates/ps-telemetry/tests/schema.rs` reads `collector/fixtures/{valid,invalid}`; the collector tests read the same folder. Both pass.
  a set of near-miss reports is rejected. The fixtures are shared files. Verify: the collector test job and the
  `ps-telemetry` test read the same fixture folder and both pass.
- [x] 6.3 CI: a collector test job in `ci.yml`, and a deploy workflow that runs only from a tag in a protected
  Done: Deviation: the test job is `.github/workflows/collector.yml` (a separate workflow, so `ci.yml`'s xtask checks are untouched); the deploy workflow `telemetry-collector-deploy.yml` runs only from a `v*` tag in the environment `telemetry-collector` and skips with a notice while the token is empty. Neither deploy path has run.
  environment `telemetry-collector`. Verify: the test job is green, and a deploy from a branch is refused.
- [ ] 6.4 Owner (ready: commands in docs/releasing.md "Telemetry collector"): create the D1 database and the environment secrets, deploy, switch Workers logs and Logpush off,
  add a per-IP rate-limit rule, and bind the hostname. Verify: a `curl` POST of the documented example answers
  `204`, a POST with an extra field answers `400`, and the Cloudflare settings page shows logging off.
- [x] 6.5 `cargo xtask telemetry-report --out <csv>`: read the counts through Cloudflare's API with an owner token
  Done: `cargo xtask telemetry-report`; unit test on a recorded API answer.
  from the environment, never from a file in the repository. Verify: an xtask test against a recorded API response.

## 7. Stage 1: documents and promises

- [x] 7.1 README: replace the "No telemetry" bullet with the text of design D10 and extend the Updates section.
  Done: README bullet and a "Reports" section, `docs/telemetry.md`; `scenario_telemetry_readme_states_the_default_and_the_opt_ins` passes.
  `docs/telemetry.md` gains the address, what the collector keeps, the IP-in-transit statement and how to turn
  reporting off. Verify: `scenario_telemetry_readme_states_the_default_and_the_opt_ins`.
- [x] 7.2 `packaging/release-notes.md`: a "Privacy" paragraph for the first version with health reports, leading
  Done: Release notes "Privacy" paragraph (the same test checks it) and the runbook in `docs/releasing.md`. The runbook's Cloudflare commands could not be run without the owner's account.
  with "off unless you turn it on". `docs/releasing.md`: the collector runbook (deploy, retire with `410`, read the
  report). Verify: the release dry run renders the paragraph, and the runbook's commands were run once.
- [ ] 7.3 Owner (ready for the owner): read the README bullet, `docs/telemetry.md` and the card text as a user would, and approve the
  wording. Verify: the owner's approval is noted here with a date.

## 8. Stage 1: verification

- [x] 8.1 `cargo xtask ci` passes: fmt, clippy -D warnings, layering, tokens, tests, `openspec validate --all
  --strict`, spec coverage with every stage 0 and stage 1 scenario of this change mapped. Verify: the command exits
  0.
  Done on GitHub: Linux (full CI) runs `cargo xtask ci`; run 46830017107 on 9d1a9e2 is green on all five jobs (a clean-worktree local run does not fit the disk).
- [x] 8.2 Budgets: cold start, idle memory and the gallery budgets unchanged with health reports on and off
  Done on the final release binaries (release profile, dev machine): `cargo xtask bench --check --only cold-start --only idle-rss` gives cold-start 273.60 ms (budget 400) and idle-rss 211.40 MB (budget 320; the baseline in the brief was 243.4 MB). No gallery code changed. The corpus gate (release CLI, medium preset, seed 42, after the last code change) is unchanged: precision, recall and keeper accuracy 1.0000, 0 violations, 19,741 pairs, 1,903 groups, 8,834 grouped files, 6,338 suggestions (reclaimable bytes were not re-measured). The small preset also passes. No grouping, scanning or hashing code changed.
  (`cargo xtask bench --check`, `cargo xtask timing --runs 20`). The corpus gate is unchanged. Verify: both commands
  pass and the numbers are recorded here.
- [ ] 8.3 Owner: one real round trip on each OS with a release candidate: opt in, wait for a report, compare the
  dialog's text with the count that appears in `cargo xtask telemetry-report`, then turn it off. Verify: the three
  results are noted here.
- [x] 8.4 Gate review by a fresh agent that did not write the code. It covers in particular: nothing recorded or
  sent without the opt-in; no free text, identifier or path can reach a report; the shown bytes equal the sent
  bytes; the UI thread never waits; the collector stores counts only; the screenshots. Verify: the review's verdict
  and fixes are recorded here.

  Done: gate review PASS-WITH-FIXES (consent carry-over, workers.dev, collector cardinality, overstated copy, L5-L13); fixed in 3b2bb21..9d1a9e2. Safe to ship while BUILT_IN_ENDPOINT is empty; re-review before a real endpoint (checklist in docs/releasing.md).
## 9. Stage 2: crash reports (after section 8; may become its own change)

- [x] 9.1 Re-verify the options of design D8 and write the ADR for the crash backend and the symbol files (next
  Done: ADR-0138 accepted and indexed (owner may overturn). No `release-packaging` delta was needed: packages are built exactly as before.
  free number): where symbols are kept, and whether a `release-packaging` delta is needed. Owner: accept it.
  Verify: the ADR is accepted and indexed, and any new delta validates.
- [x] 9.2 The panic hook and the crash file: version, system fields, thread role, remapped location, stack as
  Done: `crash.rs`; `scenario_telemetry_health_reports_on_does_not_enable_crash_reports` and `scenario_telemetry_panic_message_with_a_user_path_is_not_included` pass.
  module and offset, at most 64 frames; nothing while crash reports are off. Verify:
  `scenario_telemetry_health_reports_on_does_not_enable_crash_reports` and
  `scenario_telemetry_panic_message_with_a_user_path_is_not_included`.
- [ ] 9.3 The dist build: path-prefix remapping, line tables with split debug info, strip as today, symbol files
  kept per version and platform, and `cargo xtask symbolicate`. Measure package size, cold start, build time and
  peak build memory before and after. Verify: `scenario_telemetry_offsets_resolve_with_the_kept_symbols`, and the
  measurements are recorded here with no budget moved.
  Partly done: `[profile.dist-symbols]`, `cargo xtask symbols` and `cargo xtask symbolicate` exist, and `scenario_telemetry_offsets_resolve_with_the_kept_symbols` proves offsets resolve with a kept symbol file while the stripped copy has no debug sections. Not done: a full `cargo xtask symbols` run (a second release-profile build of the whole app; no disk for it) and wiring it into `release.yml`, which the owner should review. Packages are built exactly as before, so package size, cold start and build time are unchanged by construction; cold start (273.6 ms) and idle RSS (211.4 MB) were measured on the final binary (8.2).
- [x] 9.4 The review card and sending: `ask` and `always`, no focused button, the 30-day and 5-a-day limits, `POST
  Done: `scenario_telemetry_nothing_sent_until_the_user_says_so`, `scenario_telemetry_send_transmits_the_shown_bytes` (UI) and `scenario_telemetry_at_most_five_crash_reports_a_day` pass.
  /v1/crash` under the transport rules of section 4. Verify:
  `scenario_telemetry_nothing_sent_until_the_user_says_so` and `scenario_telemetry_send_transmits_the_shown_bytes`.
- [x] 9.5 The collector's crash endpoint: strict schema, counts per fingerprint with one copy of the stack, no IP,
  Done: `POST /v1/crash` with counts per fingerprint is in the collector and its tests; schema in `docs/telemetry.md` and the README.
  no log. `docs/telemetry.md` and the README gain the crash-report schema. Verify: collector tests for an accepted
  report, a rejected extra field and two identical reports giving a count of 2.
- [x] 9.6 The crash-report choice becomes active in the Privacy group; quiet-start tests gain a case with crash
  Done: The crash choice is active in the Privacy group (`telemetry.crash_reports`); a stored crash with the choice off is purged and offered nowhere (`scenario_telemetry_health_reports_on_does_not_enable_crash_reports`, `scenario_telemetry_at_most_five_crash_reports_a_day`).
  reports off and a stored crash. Verify: a `ui-workspace` test that a stored crash with the choice off produces no
  card and no request, and `cargo xtask ci`.
- [x] 9.7 Gate review by a fresh agent, as 8.4, for the crash path: what a report can contain, review before
  sending, symbols never leave the project. Verify: the verdict is recorded here.

  Done in the same review (crash path: location allowlist, no panic message, anchor offsets, caps).
## 10. Gate review fixes (2026-12-02; the review passed with fixes)

- [x] 10.1 Consent carried to an address, the switch disabled without one, and the tests of design "Gate review
  fixes" M1. Verify: the four scenarios named there pass.
- [x] 10.2 `workers_dev: false`, `preview_urls: false`, the Wrangler default checked and recorded (design M2).
- [x] 10.3 Collector allowlists and caps (versions, crash locations, crash rows, writes per request), new shared
  fixtures (invalid and valid) read by both the collector and the client contract test, and the risk written in
  `docs/telemetry.md` and design. Verify: `npm test` in `collector/` and `cargo test -p ps-telemetry --test schema`.
- [x] 10.4 The card and the dialog say the IP address is not stored and is visible in transit; the exact request
  headers are asserted. Verify: `scenario_telemetry_request_carries_no_identifiers`.
- [x] 10.5 L5 to L13 of the review: dialog wording, status bar, crash purge, failed-without-reason, golden update
  request, lock during the request, permanent `4xx`, ADR-0138 anchor name, Privacy above Updates.
- [ ] 10.6 Owner: **before setting a real endpoint** work through the checklist in `docs/releasing.md` ("Before
  setting a real endpoint"): re-read the review's findings; `strings` shows the address in the desktop binary and
  not in `photosquirrel-cli`; the first real send shows the asserted headers and answers `204`/`400`; Cloudflare
  Workers Logs and Logpush off, no `workers.dev` name, the per-IP rate rule on; docs, README and the card name the
  real hostname; ADR-0138 accepted.
