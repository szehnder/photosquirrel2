# Tasks

## 1. Walk and diff

- [x] 1.1 `WalkOutput::unread`: folders not listed and entries not stat-ed; the instrumented file layer can refuse a listing or an entry. Verify: `walk_reports_what_it_could_not_read`. Also: a listing that fails part-way marks its folder (or the whole source, at the root) unread; before, that error was dropped.
- [x] 1.2 `diff` keeps rows at or under an unread path (not missing, not a move candidate, counted `unread`, present with their stage). Verify: `scenario_incremental_rescan_unreadable_folder_keeps_its_files`, `scenario_incremental_rescan_entry_that_could_not_be_examined_keeps_its_files`, `scenario_incremental_rescan_copy_of_a_file_under_an_unread_folder_is_not_a_move`.
- [x] 1.3 A later scan that reads the folder marks what is gone. Verify: `scenario_incremental_rescan_later_clean_scan_marks_truly_missing_files`.

## 2. Failures that were only logged

- [x] 2.1 A failed diff marks the source incomplete and is named in `RunSummary::problems`; the run is resumable. Verify: `scenario_incremental_rescan_failed_comparison_marks_the_source_incomplete`.
- [x] 2.2 A refused write and a failed flush (before and after the summary) mark every source incomplete and are named. Verify: `scenario_incremental_rescan_failed_flush_marks_the_run_incomplete`. The flush cases are tested with the injected failure; a refused write (`submit`) takes the same path but has no test of its own.

## 3. Summary, CLI and dashboard

- [x] 3.1 `SourceSummary::unread` (first 50) with `walk_errors` as the total. Verify: `scenario_scan_progress_summary_names_the_folders_not_read`.
- [x] 3.2 CLI scan summary prints them; `--json` carries them. Verify: `scenario_scan_progress_scan_json_names_the_folders_not_read`. The CLI test takes a folder's permissions away for real, so it is Unix-only (and skips itself as root); Windows runs the engine tests, which inject the failure, but not this one.
- [x] 3.3 Run overview and the dashboard's notice. Verify: `scenario_scan_progress_dashboard_says_folders_were_not_read`. Headless test on the simulated backend; no screenshot was taken (the owner's desktop was in use). The incomplete line no longer says "went offline" when the run recorded a problem.

## 4. Docs

- [x] 4.1 README (rescans) and release notes say that an unreadable folder changes nothing. Verify: the texts.

## 5. Follow-ups (not done here)

- [ ] 5a The dashboard offers **Resume** for a completed run that is incomplete because of a problem (the CLI's `scan --resume` and the engine already resume it); today the summary only says "Scan again to finish".
- [ ] 5b A test that makes the catalog writer refuse a write mid-run (needs a writer fault hook in the catalog crate).
- [ ] 5c A source whose folder stays unreadable keeps its rows present for good; consider saying since when in the Sources row.
- [ ] 5d Run the CLI scenario on Windows with an ACL-denied folder.

## 6. Verification

- [x] 6.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`). On this Mac `cargo xtask ci` stops at clippy on `crates/ui-workspace/src/net.rs:59` (imports unused outside Linux; not part of this change), so the other steps were run one by one: clippy of the touched crates clean, layering OK, design tokens OK, timing pass OK, spec coverage 0 unmapped for this change. `cargo test --workspace`: 183 test binaries pass; 13 tests in 10 binaries fail, all of them the same way on the commit before this branch's work (10 `ui-workspace` palette, settings-window, shortcut and theming tests, `ui-theme` `bundled_fonts_register_offline`, the CLI's HEIC wording test, and the `ps-scan` poster-timeout test when its file runs together). Linux CI is the full gate.
- [x] 6.2 `openspec validate rescan-walk-error-guard --strict`.
- [x] 6.3 Corpus gate unchanged: `photosquirrel-cli eval-corpus` on the medium preset. Medium preset, seed 42 (10,173 files): precision 1.0000, recall 1.0000, keeper accuracy 1.0000, 0 must-not-merge violations, gate PASS. `rescan-nochange-100k`: 0.26 s (budget 4 s).
