# Tasks

## 1. Plan

- [x] 1.1 `CopyRef::read_from`, `SourceInfo::label`; the planner resolves where each keeper-set file is read from (itself, or an identical online member with a full identity). Verify: `scenario_export_identical_online_copy_is_read`, `scenario_export_lesser_online_copy_is_not_read`, `scenario_export_sampled_identity_is_not_substituted`.
- [x] 1.2 `PlannedFile::instead_of`, `PlanTotals::substituted`; `Unavailable` with the volume label, `also_on` and `readable`; `Plan::drives_to_connect`. Verify: `scenario_export_unavailable_file_names_the_drives_to_connect`, `scenario_export_offline_source_files_deferred`.
- [x] 1.3 Sets stay whole. Verify: `scenario_export_pair_files_read_from_their_own_copies`, `scenario_export_pair_with_one_unreadable_file_stays_unavailable`, `scenario_export_live_photo_read_from_identical_copies`.
- [x] 1.4 Upgrades read an identical copy. Verify: `scenario_export_upgrade_reads_an_identical_copy_of_an_offline_keeper`.

## 2. Execute, manifest, dispositions

- [x] 2.1 Manifest `instead_of`; the ledger row names the copy read (no executor change beyond the manifest field). Verify: `scenario_export_manifest_names_the_copy_read_and_the_keeper`, `scenario_export_changed_copy_fails_verification`.
- [x] 2.2 Idempotence. Verify: `scenario_export_export_again_after_the_drive_returns_copies_nothing`.
- [x] 2.3 Dispositions by content (no code change). Verify: `scenario_completion_report_keeper_and_the_copy_read_are_both_accounted_for`.
- [x] 2.4 Budget. Verify: `export-replan-50k` within 800 ms (`cargo xtask bench`). Measured 208.39 ms (`cargo xtask bench --check --only export-replan-50k`, this Mac).

## 3. Service, CLI

- [x] 3.1 The export input carries volume labels and quarantine paths of members. Verify: `scenario_best_copy_offline_keeper_stays_the_keeper`, `scenario_completion_report_cleanup_after_an_export_from_a_copy`.
- [x] 3.2 CLI dry run and run: the copy read, the keeper, the drives to connect; `--json`. Verify: `scenario_export_cli_dry_run_names_the_copy_read`.

## 4. App

- [x] 4.1 Plan summary: files read from identical copies; the unavailable tile names drives by label. Verify: `scenario_export_plan_summary_counts_copies_read_in_place_of_offline_keepers` (headless). The test reads the notes from the demo backend's plan; the mapping from a real plan to those notes is covered by the texts' own assertions and the CLI scenario, not by a UI test on a real catalog. No screenshot was taken (the owner's desktop was in use).
- [x] 4.2 Duplicates: member cards and the keeper tile show offline. Verify: `scenario_duplicate_review_offline_member_and_keeper_are_marked` (headless).

## 5. Docs

- [x] 5.1 README (export) and release notes. Verify: the texts.

## 6. Follow-ups (not done here)

- [ ] 6a An offline keeper that is already exported and has no identical online copy is still listed as unavailable (unchanged behaviour); nothing needs reading for it.
- [ ] 6b The Export view's example rows do not mark a file as read from a copy; only the note and the CLI name them.
- [ ] 6c A filing date that comes from the keeper's own XMP sidecar cannot be read while its drive is offline; the file is then filed by the next date source and stays there (ADR-0071) when the drive returns.
- [ ] 6d Files with sampled identities could substitute once the catalog records a full hash for them (ADR-0140, Revisit when).

## 7. Verification

- [x] 7.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`). On this Mac `cargo xtask ci` stops at clippy on `crates/ui-workspace/src/net.rs:59,61` (not part of this change), so the steps were run one by one: `cargo fmt --all -- --check` clean; clippy `-D warnings` clean for `ps-export`, `ps-service`, `photosquirrel-cli` (all targets) and for `ui-workspace` (lib and the two touched test files; its lib-test target stops at `net.rs`); `layering OK (19 crates checked)`; `design tokens OK`; spec coverage: all 18 scenarios of this change mapped (the 12 unmapped ones are `windows-signing`'s). Tests: `ps-export` and `ps-service` all pass; `photosquirrel-cli` all but the HEIC wording test; `ui-workspace` all but 10 palette, settings-window, shortcut and theming tests; those 11 fail the same way before this change. Linux CI is the full gate.
- [x] 7.2 `openspec validate export-online-copy --strict`.
- [x] 7.3 Corpus gate unchanged (`photosquirrel-cli eval-corpus`). Medium preset, seed 42 (10,173 files): precision 1.0000, recall 1.0000, keeper accuracy 1.0000, 0 must-not-merge violations, gate PASS.
