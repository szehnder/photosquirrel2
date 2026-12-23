# Tasks

## 1. Plan

- [ ] 1.1 `CopyRef::read_from`, `SourceInfo::label`; the planner resolves where each keeper-set file is read from (itself, or an identical online member with a full identity). Verify: `scenario_export_identical_online_copy_is_read`, `scenario_export_lesser_online_copy_is_not_read`, `scenario_export_sampled_identity_is_not_substituted`.
- [ ] 1.2 `PlannedFile::instead_of`, `PlanTotals::substituted`; `Unavailable` with the volume label, `also_on` and `readable`; `Plan::drives_to_connect`. Verify: `scenario_export_unavailable_file_names_the_drives_to_connect`, `scenario_export_offline_source_files_deferred`.
- [ ] 1.3 Sets stay whole. Verify: `scenario_export_pair_files_read_from_their_own_copies`, `scenario_export_pair_with_one_unreadable_file_stays_unavailable`, `scenario_export_live_photo_read_from_identical_copies`.
- [ ] 1.4 Upgrades read an identical copy. Verify: `scenario_export_upgrade_reads_an_identical_copy_of_an_offline_keeper`.

## 2. Execute, manifest, dispositions

- [ ] 2.1 Manifest `instead_of`; the ledger row names the copy read (no executor change beyond the manifest field). Verify: `scenario_export_manifest_names_the_copy_read_and_the_keeper`, `scenario_export_changed_copy_fails_verification`.
- [ ] 2.2 Idempotence. Verify: `scenario_export_export_again_after_the_drive_returns_copies_nothing`.
- [ ] 2.3 Dispositions by content (no code change). Verify: `scenario_completion_report_keeper_and_the_copy_read_are_both_accounted_for`.
- [ ] 2.4 Budget. Verify: `export-replan-50k` within 800 ms (`cargo xtask bench`).

## 3. Service, CLI

- [ ] 3.1 The export input carries volume labels and quarantine paths of members. Verify: `scenario_best_copy_offline_keeper_stays_the_keeper`, `scenario_completion_report_cleanup_after_an_export_from_a_copy`.
- [ ] 3.2 CLI dry run and run: the copy read, the keeper, the drives to connect; `--json`. Verify: `scenario_export_cli_dry_run_names_the_copy_read`.

## 4. App

- [ ] 4.1 Plan summary: files read from identical copies; the unavailable tile names drives by label. Verify: `scenario_export_plan_summary_counts_copies_read_in_place_of_offline_keepers` (headless).
- [ ] 4.2 Duplicates: member cards and the keeper tile show offline. Verify: `scenario_duplicate_review_offline_member_and_keeper_are_marked` (headless).

## 5. Docs

- [ ] 5.1 README (export) and release notes. Verify: the texts.

## 6. Verification

- [ ] 6.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`).
- [ ] 6.2 `openspec validate export-online-copy --strict`.
- [ ] 6.3 Corpus gate unchanged (`photosquirrel-cli eval-corpus`).
