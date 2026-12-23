# Tasks

## 1. Lanes by volume

- [x] 1.1 A run source carries its volume identity (found at scan start, else recorded); `ScanOptions::lane_volume` overrides it in tests. `lane_groups` groups sources. Verify: `lane_groups_by_volume_identity`.
- [x] 1.2 One lane per group: the dispatcher reads its sources in order, readers take (source, file). Verify: `scenario_scanning_sources_on_one_volume_share_a_lane`, `scenario_scanning_sources_without_a_volume_identity_keep_their_own_lanes`.
- [x] 1.3 A lost source stops only its own files. Verify: `scenario_scanning_lost_source_does_not_stop_its_lane`.
- [x] 1.4 Existing lane, memory and control tests state the arrangement they need. Verify: `cargo test -p ps-scan` (all pass but `scenario_incremental_rescan_temporary_failure_leaves_the_video_waiting`, which fails on macOS on the base commit too).

## 2. Docs

- [x] 2.1 README (scanning several folders of one drive) and release notes. Verify: the texts.

## 3. Verification

- [x] 3.1 The steps of `cargo xtask ci` run one by one (as a whole it stops on macOS at a clippy finding in `ui-workspace` that another branch fixes): fmt clean, clippy `-p ps-scan --all-targets -D warnings` clean, `layering OK (19 crates checked)`, `design tokens OK`, spec coverage `1014 scenarios, 1002 mapped, 12 unmapped (0 in archived specs)` (the 12 are the in-flight `windows-signing`).
- [x] 3.2 `openspec validate lanes-per-volume --strict`.
- [x] 3.3 Budgets: `scan-analysis-12mp 2.01 ms (budget 6.67 ms)`, `rescan-nochange-100k 0.26 s (budget 4 s)`, `all 2 budgets met`; the ignored timing tests of `control` and `budgets` pass (cancel and pause within 250 ms, control latency with concurrent readers); corpus gate (seed 42, medium, three folders of one volume, now one lane): precision 1.0000, recall 1.0000, keeper accuracy 1.0000, 0 must-not-merge violations, PASS. The 10173-file scan took 9.6 to 12.5 s with one lane and 8.8 s (before) to 19-21 s (same day, per-source lanes restored for the comparison) with three, on a machine other builds were using: no difference that the noise allows to state.

## Follow-ups (not in this change)

- Two partitions of one hard disk, and two folders of one network share, still get a lane each (ADR-0147).
- Walks of several folders of one hard disk still run at the same time.
- The scan dashboard does not say that a source waits for another folder of its drive; its row shows no readers.
