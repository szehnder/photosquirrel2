# Tasks

## 1. Walk and diff

- [ ] 1.1 `WalkOutput::unread`: folders not listed and entries not stat-ed; the instrumented file layer can refuse a listing or an entry. Verify: `walk_reports_what_it_could_not_read`.
- [ ] 1.2 `diff` keeps rows at or under an unread path (not missing, not a move candidate, counted `unread`, present with their stage). Verify: `scenario_incremental_rescan_unreadable_folder_keeps_its_files`, `scenario_incremental_rescan_entry_that_could_not_be_examined_keeps_its_files`, `scenario_incremental_rescan_copy_of_a_file_under_an_unread_folder_is_not_a_move`.
- [ ] 1.3 A later scan that reads the folder marks what is gone. Verify: `scenario_incremental_rescan_later_clean_scan_marks_truly_missing_files`.

## 2. Failures that were only logged

- [ ] 2.1 A failed diff marks the source incomplete and is named in `RunSummary::problems`; the run is resumable. Verify: `scenario_incremental_rescan_failed_comparison_marks_the_source_incomplete`.
- [ ] 2.2 A refused write and a failed flush (before and after the summary) mark every source incomplete and are named. Verify: `scenario_incremental_rescan_failed_flush_marks_the_run_incomplete`.

## 3. Summary, CLI and dashboard

- [ ] 3.1 `SourceSummary::unread` (first 50) with `walk_errors` as the total. Verify: `scenario_scan_progress_summary_names_the_folders_not_read`.
- [ ] 3.2 CLI scan summary prints them; `--json` carries them. Verify: `scenario_scan_progress_scan_json_names_the_folders_not_read`.
- [ ] 3.3 Run overview and the dashboard's notice. Verify: `scenario_scan_progress_dashboard_says_folders_were_not_read`.

## 4. Docs

- [ ] 4.1 README (rescans) and release notes say that an unreadable folder changes nothing. Verify: the texts.

## 5. Verification

- [ ] 5.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`).
- [ ] 5.2 `openspec validate rescan-walk-error-guard --strict`.
- [ ] 5.3 Corpus gate unchanged: `photosquirrel-cli eval-corpus` on the medium preset.
