# Tasks

## 1. Reuse

- [x] 1.1 Catalog: the donor query (full identity, complete, current) and the score of a content. Verify: `scenario_scanning_only_a_current_complete_row_is_taken_over`.
- [x] 1.2 Analysis: take the donor's hashes and the stored preview, decode nothing; count it in the run summary. Verify: `scenario_scanning_identical_copy_takes_over_the_analysis` (rows equal to a scan that decodes), `scenario_scanning_copy_of_a_video_takes_its_poster_frame`.
- [x] 1.3 Not taken: a row without a preview, a preview that is not stored. Verify: `scenario_scanning_copy_of_a_file_without_a_preview_is_decoded_itself`, `scenario_scanning_copy_whose_preview_is_not_stored_is_decoded`.
- [x] 1.4 Path facts per file. Verify: `scenario_scanning_copy_keeps_the_dates_of_its_own_path`.
- [x] 1.5 Shot quality per content. Verify: `scenario_scanning_copy_takes_the_shot_quality_score`.

## 2. Budget

- [x] 2.1 `rescan-identical-backup`, with the same scan decoded printed beside it; `scan-analysis-12mp` keeps decoding. Verify: `scenario_scanning_identical_backup_scan_within_budget`: decoded again 3.31 s = 1.65 ms per file = 604 files/s; taken over 0.28 s = 0.14 ms per file = 7241 files/s (12.0x) on 17 CPU workers (development Mac, release, other builds running). `cargo xtask bench --check`: `rescan-identical-backup 0.17 ms (budget 1 ms)`, `scan-analysis-12mp 1.86 ms (budget 6.67 ms)`.

## 3. Docs

- [x] 3.1 README and release notes. Verify: the texts.

## 4. Verification

- [x] 4.1 `cargo xtask ci` on this tree (the change archived): `spec coverage: 1033 scenarios, 1021 mapped, 12 unmapped (0 in archived specs)`, `CI passed.`, exit status 0 (the 12 are the in-flight `windows-signing`). Two earlier runs each stopped at one test target whose scan was over before the test interrupted it; see the follow-ups.
- [x] 4.2 `openspec validate identical-copy-reuse --strict`.
- [x] 4.3 Corpus gate unchanged (`photosquirrel-cli eval-corpus` on the medium corpus, seed 42, three folders): precision 1.0000, recall 1.0000, keeper accuracy 1.0000, 0 must-not-merge violations, 19741 true pairs, 19741 result pairs, 19741 correct, PASS, as recorded by `lanes-per-volume` before this change; the scan took over 3,369 of its 8,881 analysed files.

## Follow-ups (not in this change)

- The whole file is still read: a copy costs its read and its hash.
- A TIFF decoded while it is read (ADR-0086) is decoded before its identity is known and gains nothing.
- A copy of a file that has only a placeholder is analysed itself.
- The scan dashboard and the CLI's text output do not show the count (`reused` is in the run summary and `scan --json`).
- Tests that relied on a scan of the small corpus lasting long enough by its decoding were made to state what keeps their scan alive, since byte copies are no longer decoded: the kill test's child waits 25 ms per file (was 2 ms; the scan was over within the parent's 400 ms once), the CLI's second-process test starts its scan paused on battery through the fake power supply (paused from outside after the first files it failed 12 of 12 runs here, and 3 of 4 with the reuse turned off), and the CLI's interrupt tests configure a poster-frame tool that takes half a second per video. Each then passed 8, 10 and 12 runs in a row.
