# Tasks

## 1. Volume lookup

- [ ] 1.1 macOS: `statfs` + `getattrlist` (UUID, label, type, device, local or network) and the I/O registry's medium type, in one `unsafe` module; a UUID-only lookup for the root check. Verify: `scenario_sources_volume_of_a_folder_identified_on_macos_and_windows` (macOS).
- [ ] 1.2 Windows: mount point, serial number as UUID, label, filesystem, drive type, seek-penalty query. Verify: `cargo check -p ps-scan --tests --target x86_64-pc-windows-msvc` here; `scenario_sources_volume_of_a_folder_identified_on_macos_and_windows` on the Windows runner.
- [ ] 1.3 Linux: the label from `/dev/disk/by-label` (`VolumeIo::label`, default none). Verify: `linux_label_escapes_are_decoded`, `cargo check -p ps-scan --tests --target x86_64-unknown-linux-gnu`.
- [ ] 1.4 The device hint carries `label=` (percent-encoded) and `seen=`; the other parts are untouched. Verify: `scenario_sources_label_with_separators_survives_storage`.

## 2. Root check and source report

- [ ] 2.1 The root check answers online, not there or another volume; `SourceInfo` reports `other_volume`, `volume_label`, `last_seen_ms`. Verify: `scenario_sources_another_drive_at_the_same_path_is_refused`.
- [ ] 2.2 `SetSourceSeen` in the catalog writer (edits the stored hint in its transaction; a foreign hint is left alone); written at scan start, re-link and an owner's refresh (at most once a minute). Verify: `set_source_seen_keeps_the_other_hint_parts` (ps-catalog), `scenario_sources_label_and_last_seen_reported`, `scenario_sources_last_seen_does_not_advance_while_offline`.
- [ ] 2.3 A scan with another volume at the root marks nothing missing and adds nothing. Verify: `scenario_incremental_rescan_rescan_with_another_drive_at_the_path_marks_nothing_missing`.

## 3. Real volumes

- [ ] 3.1 macOS: two HFS+ disk images made with `hdiutil` in a temp dir under the target directory, mounted at one folder without showing in Finder; skipped with a message where `hdiutil` is missing. Verify: `scenario_sources_two_disk_images_at_one_mount_point_are_two_volumes`, `scenario_sources_real_second_drive_at_the_mount_point_is_refused`.
- [ ] 3.2 Windows: the same two scenarios on two VHDs made with `diskpart`; skipped with a message when `diskpart` cannot create or attach one (a runner that is not elevated). Verify: on the Windows runner (not runnable here).

## 4. Sources row and CLI

- [ ] 4.1 `SourceRow` carries the label, the last-seen time and the other-drive mark; an offline row says "Last seen …", another drive's row says so and names Re-link. Verify: `scenario_sources_sources_row_shows_the_volume_label_and_last_seen`.
- [ ] 4.2 `sources list`: `volume_label`, `last_seen_ms` and `other_volume` in `--json`, a line under the table for another drive. Verify: `sources_list_json_reports_label_and_last_seen` (CLI test).

## 5. Docs

- [ ] 5.1 ADR-0139 and its index row; README Sources section; release notes. Verify: the texts name the rule.

## 6. Follow-ups (not in this change)

- [ ] 6.1 Dedicated catalog columns for the volume label and the last-seen time (a migration; another branch owns 0028 and up), then drop `label=` and `seen=` from the hint.
- [ ] 6.2 A source added before this version has no recorded UUID until its next scan; another drive at its path at that scan is still taken for it. Decide whether the first identification should check the content fingerprint (cost: up to 64 file reads once per such source; a mismatch must not lock a drive out).
- [ ] 6.3 Windows: run the VHD scenarios on an elevated runner if the self-hosted one skips them.

## 7. Verification

- [ ] 7.1 `cargo xtask ci` passes; every scenario maps to a test (`cargo xtask spec-coverage`).
- [ ] 7.2 `openspec validate volume-identity-macos-windows --strict`.
- [ ] 7.3 `rescan-nochange-100k` unchanged (the lookup is per source, not per file): `cargo xtask bench --check` where the baseline exists.
