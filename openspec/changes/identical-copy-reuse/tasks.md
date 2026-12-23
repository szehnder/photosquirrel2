# Tasks

## 1. Reuse

- [ ] 1.1 Catalog: the donor query (full identity, complete, current) and the score of a content. Verify: `scenario_scanning_only_a_current_complete_row_is_taken_over`.
- [ ] 1.2 Analysis: take the donor's hashes and the stored preview, decode nothing; count it in the run summary. Verify: `scenario_scanning_identical_copy_takes_over_the_analysis` (rows equal to a scan that decodes), `scenario_scanning_copy_of_a_video_takes_its_poster_frame`.
- [ ] 1.3 Not taken: a row without a preview, a preview that is not stored. Verify: `scenario_scanning_copy_of_a_file_without_a_preview_is_decoded_itself`, `scenario_scanning_copy_whose_preview_is_not_stored_is_decoded`.
- [ ] 1.4 Path facts per file. Verify: `scenario_scanning_copy_keeps_the_dates_of_its_own_path`.
- [ ] 1.5 Shot quality per content. Verify: `scenario_scanning_copy_takes_the_shot_quality_score`.

## 2. Budget

- [ ] 2.1 `rescan-identical-backup`, with the same scan decoded printed beside it; `scan-analysis-12mp` keeps decoding. Verify: `scenario_scanning_identical_backup_scan_within_budget`, `cargo xtask bench --check --only rescan-identical-backup --only scan-analysis-12mp`.

## 3. Docs

- [ ] 3.1 README and release notes. Verify: the texts.

## 4. Verification

- [ ] 4.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`).
- [ ] 4.2 `openspec validate identical-copy-reuse --strict`.
- [ ] 4.3 Corpus gate unchanged (`photosquirrel-cli eval-corpus` on the medium corpus).
