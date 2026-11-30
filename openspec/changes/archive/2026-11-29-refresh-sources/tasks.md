# Tasks

## 1. Engine

- [x] 1.1 Bounded online check: each root on its own thread, limit `ScanOptions::online_check_timeout` (5 s), timeout means offline, a root whose thread is still stuck is offline without a new thread. Verify: `scenario_sources_hung_root_is_offline_within_the_limit` and `scenario_sources_hung_root_is_not_checked_twice` and `scenario_sources_overlapping_refreshes_share_one_check`.
- [x] 1.2 A reconnected root goes online through a refresh, a wrong volume stays offline, a scan starts on it without a restart. Verify: `scenario_sources_reconnected_source_goes_online_on_refresh`, `scenario_sources_empty_mount_point_of_another_volume_stays_offline`, `scenario_sources_reconnected_source_can_be_scanned`.
- [x] 1.3 `CatalogBackend::sources()` clears the Library's source cache. Verify: `scenario_scan_progress_library_marks_follow_a_recheck` (real backend, ui-workspace).

## 2. Sources view and shell

- [x] 2.1 `ScanMonitor::recheck_sources` with coalescing, the 10 s rule for focus, and `refresh_note`. Verify: `scenario_scan_progress_refresh_while_checking_is_coalesced`, `scenario_scan_progress_refresh_names_the_source_that_came_back`.
- [x] 2.2 Refresh button in the Sources header with the busy state, and the palette command "Refresh sources". Verify: `scenario_scan_progress_refresh_button_rechecks_the_sources`, `scenario_app_shell_refresh_sources_command_in_the_palette`.
- [x] 2.3 Window activation: recheck when a source is offline, at most every 10 s, never when all are online, never on deactivation. Verify: `scenario_app_shell_focus_rechecks_offline_sources`, `scenario_app_shell_focus_skips_when_every_source_is_online`, `scenario_app_shell_focus_recheck_is_debounced`.
- [x] 2.4 A source that came back is not scanned by itself. Verify: `scenario_scan_progress_source_back_online_is_not_scanned_by_itself`.

## 3. CLI

- [x] 3.1 `sources` re-checks on every call. The CLI's observer catalog cannot store a status, so `refresh_sources` now reports the fresh one without storing it (before, `sources` failed with "read-only" whenever a status changed). Verify: `scenario_cli_sources_list_rechecks_every_source`.

## 4. Docs and screenshots

- [x] 4.1 ADR-0136, `docs/gpui-notes.md` (window activation), README Sources section, release notes "What's new in 0.6.1". Verify: the text names Refresh and the focus check.
- [x] 4.2 Screenshots of the Sources view with a source offline and after the refresh (online), dark and light, under `target/agent-review/screenshots/refresh-sources/` (not committed). The harness captures only the first frames, so the busy state and the "back online" line are proven by the headless scenarios, not the PNGs.

## 5. Verification

- [x] 5.1 `cargo xtask ci` passes and every new scenario maps to a passing test (`cargo xtask spec-coverage`); the corpus gate is unchanged. Corpus gate, release CLI, medium preset seed 42, drive-a/b/c: 10,173 files in 29.2 s, 0 errors; `eval-corpus` precision, recall and keeper accuracy 1.0000, 0 must-not-merge violations, 19,741/19,741 pairs, 1,903 keeper groups, gate PASS. Re-run after the gate-review fixes (head 30fb561): Linux full CI green, corpus gate again 1.0000, 0 violations, 19,741/19,741 pairs, 1,903 groups.
- [x] 5.2 `openspec validate refresh-sources --strict` passes.
- [x] 5.3 Gate review by a fresh agent that did not write the code.
  Done: PASS-WITH-FIXES (M1 panic-safe check, M2 scan-start limit and no downgrade on timeout during a scan, L3, L4, L6); fixed in 30fb561; run 46331342594 green on all five jobs. Still for the owner: confirm the focus trigger once on the live KDE Wayland desktop.
- [x] 5.4 Gate-review fixes: panic-safe check guard, 30 s scan-start limit, no timeout downgrade during a scan, volume-keyed joins, robust `rechecking` clear. Verify: `scenario_sources_panicking_check_reads_offline_then_recovers`, `scenario_sources_slow_root_is_waited_for_longer_when_a_scan_starts`, `scenario_sources_timeout_during_a_scan_keeps_the_stored_status`.
