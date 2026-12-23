# Tasks

## 1. Summary

- [x] 1.1 `ps_export::summarize_drives`: photos by content identity, library standing, other sources, same drive, verdict and cover. Verify: `cargo test -p ps-export --lib summary`.
- [x] 1.2 `Exports::drive_summary` with the library check, source names, headline and breakdown. Verify: `scenario_sources_photos_only_on_a_source_are_counted`, `scenario_sources_resized_version_elsewhere_is_not_a_copy`, `scenario_sources_file_identified_by_samples_is_never_a_copy`, `scenario_sources_another_folder_of_the_same_drive_is_not_elsewhere`.
- [x] 1.3 The verdict. Verify: `scenario_sources_safe_to_wipe_when_every_photo_is_in_the_library`, `scenario_sources_identical_copies_elsewhere_give_the_weaker_statement`, `scenario_sources_source_not_fully_examined_is_never_called_safe`, `scenario_sources_library_copy_that_is_gone_does_not_count`.
- [x] 1.4 Agreement with the report. Verify: `scenario_completion_report_drive_summary_agrees_with_the_report`.
- [x] 1.5 Budget `drive-summary`. Verify: `scenario_performance_budgets_drive_summary_within_budget`, `cargo xtask bench --check --only drive-summary`: `drive-summary 2.35 s (budget 5 s)`, `all 1 budgets met`; recorded in `perf-baseline.json` from the Mac.

## 2. CLI

- [x] 2.1 `sources summary [SOURCE]` with `--json`. Verify: `scenario_cli_sources_summary_answers_from_the_catalog`, `scenario_cli_every_subcommand_has_help`.

## 3. App

- [x] 3.1 `GalleryQuery::only_on` and the Library chip. Verify: `scenario_gallery_only_on_this_drive_lists_those_photos`.
- [x] 3.2 Sources view: summary line, Details, the Library link. Verify: `scenario_sources_sources_row_shows_the_drive_summary`, `scenario_gallery_only_on_this_drive_opens_the_library` (headless).

## 4. Docs

- [x] 4.1 README and release notes. Verify: the texts.

## 5. Verification

- [x] 5.1 The steps of `cargo xtask ci` run one by one before archiving: fmt clean; clippy `-p ps-export -p ps-service -p photosquirrel-cli -p ui-workspace --all-targets -D warnings` clean; `layering OK (19 crates checked)`; `design tokens OK`; `cargo test -p xtask` 106 passed; the test targets of the crates touched (`ps-export --lib` 26, `ps-service` `drive_summary` 10, `library` 7, `export_service` 8, `online_copy` 3, `photosquirrel-cli --test cli` 44, `ui-workspace` `scan_dashboard` 38, `gallery` 21, `damaged` 3) pass; spec coverage `1025 scenarios, 1013 mapped, 12 unmapped (0 in archived specs)` (the 12 are the in-flight `windows-signing`). The whole `cargo xtask ci` is run once at the end of the session, after `identical-copy-reuse`.
- [x] 5.2 `openspec validate drive-summary --strict`.

## Follow-ups (not in this change)

- The Library has no control of its own for "Only on this drive", and does not remember it; that belongs to `library-filters` (another branch). The chip only removes it.
- The summaries are read when the Sources view opens, on Refresh and when a scan ends, not after an export or a regroup while the view stays open.
- The pass reads every file row with all its columns, like the completion report; a narrower catalog read would speed up both.
- Two partitions of one disk count as two drives; a network share without a volume identity is a drive of its own.
- Library copies are checked for presence and size, not hashed; Verify in Reports does that.
- No screenshot review of the Sources view was made (no window is opened on this Mac).
