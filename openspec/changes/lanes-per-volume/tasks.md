# Tasks

## 1. Lanes by volume

- [ ] 1.1 A run source carries its volume identity (found at scan start, else recorded); `ScanOptions::lane_volume` overrides it in tests. `lane_groups` groups sources. Verify: `lane_groups_by_volume_identity`.
- [ ] 1.2 One lane per group: the dispatcher reads its sources in order, readers take (source, file). Verify: `scenario_scanning_sources_on_one_volume_share_a_lane`, `scenario_scanning_sources_without_a_volume_identity_keep_their_own_lanes`.
- [ ] 1.3 A lost source stops only its own files. Verify: `scenario_scanning_lost_source_does_not_stop_its_lane`.
- [ ] 1.4 Existing lane, memory and control tests state the arrangement they need. Verify: `cargo test -p ps-scan`.

## 2. Docs

- [ ] 2.1 README (scanning several folders of one drive) and release notes. Verify: the texts.

## 3. Verification

- [ ] 3.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`).
- [ ] 3.2 `openspec validate lanes-per-volume --strict`.
- [ ] 3.3 Budgets: `rescan-nochange-100k`, `scan-analysis-12mp` (`cargo xtask bench --check`), the timing pass (`cargo xtask timing`), and the corpus gate (`photosquirrel-cli eval-corpus`).
