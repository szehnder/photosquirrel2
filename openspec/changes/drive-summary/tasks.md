# Tasks

## 1. Summary

- [ ] 1.1 `ps_export::summarize_drives`: photos by content identity, library standing, other sources, same drive, verdict and cover. Verify: `cargo test -p ps-export --lib summary`.
- [ ] 1.2 `Exports::drive_summary` with the library check, source names, headline and breakdown. Verify: `scenario_sources_photos_only_on_a_source_are_counted`, `scenario_sources_resized_version_elsewhere_is_not_a_copy`, `scenario_sources_file_identified_by_samples_is_never_a_copy`, `scenario_sources_another_folder_of_the_same_drive_is_not_elsewhere`.
- [ ] 1.3 The verdict. Verify: `scenario_sources_safe_to_wipe_when_every_photo_is_in_the_library`, `scenario_sources_identical_copies_elsewhere_give_the_weaker_statement`, `scenario_sources_source_not_fully_examined_is_never_called_safe`, `scenario_sources_library_copy_that_is_gone_does_not_count`.
- [ ] 1.4 Agreement with the report. Verify: `scenario_completion_report_drive_summary_agrees_with_the_report`.
- [ ] 1.5 Budget `drive-summary`. Verify: `scenario_performance_budgets_drive_summary_within_budget`, `cargo xtask bench --check --only drive-summary`.

## 2. CLI

- [ ] 2.1 `sources summary [SOURCE]` with `--json`. Verify: `scenario_cli_sources_summary_answers_from_the_catalog`, `scenario_cli_every_subcommand_has_help`.

## 3. App

- [ ] 3.1 `GalleryQuery::only_on` and the Library chip. Verify: `scenario_gallery_only_on_this_drive_lists_those_photos`.
- [ ] 3.2 Sources view: summary line, Details, the Library link. Verify: `scenario_sources_sources_row_shows_the_drive_summary`, `scenario_gallery_only_on_this_drive_opens_the_library` (headless).

## 4. Docs

- [ ] 4.1 README and release notes. Verify: the texts.

## 5. Verification

- [ ] 5.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`).
- [ ] 5.2 `openspec validate drive-summary --strict`.
