# Tasks

## 1. Engine

- [ ] 1.1 Bounded online check: each root on its own thread, limit `ScanOptions::online_check_timeout` (5 s), timeout means offline, a root whose thread is still stuck is offline without a new thread. Verify: `scenario_sources_hung_root_is_offline_within_the_limit` and `scenario_sources_hung_root_is_not_checked_twice`.
- [ ] 1.2 A reconnected root goes online through a refresh, a wrong volume stays offline, a scan starts on it without a restart. Verify: `scenario_sources_reconnected_source_goes_online_on_refresh`, `scenario_sources_empty_mount_point_of_another_volume_stays_offline`, `scenario_sources_reconnected_source_can_be_scanned`.
- [ ] 1.3 `CatalogBackend::sources()` clears the Library's source cache. Verify: `scenario_scan_progress_library_marks_follow_a_recheck` (real backend, ui-workspace).

## 2. Sources view and shell

- [ ] 2.1 `ScanMonitor::recheck_sources` with coalescing, the 10 s rule for focus, and `refresh_note`. Verify: `scenario_scan_progress_refresh_while_checking_is_coalesced`, `scenario_scan_progress_refresh_names_the_source_that_came_back`.
- [ ] 2.2 Refresh button in the Sources header with the busy state, and the palette command "Refresh sources". Verify: `scenario_scan_progress_refresh_button_rechecks_the_sources`, `scenario_app_shell_refresh_sources_command_in_the_palette`.
- [ ] 2.3 Window activation: recheck when a source is offline, at most every 10 s, never when all are online, never on deactivation. Verify: `scenario_app_shell_focus_rechecks_offline_sources`, `scenario_app_shell_focus_skips_when_every_source_is_online`, `scenario_app_shell_focus_recheck_is_debounced`.
- [ ] 2.4 A source that came back is not scanned by itself. Verify: `scenario_scan_progress_source_back_online_is_not_scanned_by_itself`.

## 3. CLI

- [ ] 3.1 `sources` re-checks on every call. Verify: `scenario_cli_sources_list_rechecks_every_source`.

## 4. Docs and screenshots

- [ ] 4.1 ADR-0136, `docs/gpui-notes.md` (window activation), README Sources section, release notes "What's new in 0.6.1". Verify: the text names Refresh and the focus check.
- [ ] 4.2 Screenshots of the Sources view with a source offline and after the refresh, dark and light, under `target/agent-review/screenshots/refresh-sources/` (not committed).

## 5. Verification

- [ ] 5.1 `cargo xtask ci` passes and every new scenario maps to a passing test (`cargo xtask spec-coverage`); the corpus gate is unchanged.
- [ ] 5.2 `openspec validate refresh-sources --strict` passes.
- [ ] 5.3 Gate review by a fresh agent that did not write the code.
