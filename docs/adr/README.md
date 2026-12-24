# Architecture decision records

One decision per file, never edited once accepted (supersede instead). Template: [template.md](template.md).

| # | Decision |
|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions |
| [0002](0002-rust-and-native-gpui-ui.md) | Rust everywhere, native GPU UI with GPUI (gpui-kit) |
| [0003](0003-layered-cargo-workspace.md) | Layered Cargo workspace |
| [0004](0004-non-destructive-by-construction.md) | Non-destructive by construction |
| [0005](0005-sqlite-catalog-single-writer.md) | SQLite catalog with a single batching writer |
| [0006](0006-source-and-volume-identity.md) | Sources and volume identity |
| [0007](0007-incremental-rescan-by-stat-fingerprint.md) | Incremental rescans by stat fingerprint |
| [0008](0008-resumable-staged-pipeline.md) | Resumable staged pipeline with cooperative cancellation |
| [0009](0009-threaded-pipeline-with-io-lanes.md) | Threaded pipeline with per-volume I/O lanes |
| [0010](0010-single-read-analysis.md) | Probe first, then a single full read per file |
| [0011](0011-content-identity.md) | Content identity: BLAKE3, sampled hashing for large videos |
| [0012](0012-perceptual-hashing-and-index.md) | Perceptual hashes and a near-duplicate index |
| [0013](0013-duplicate-grouping-rules.md) | Duplicate grouping: same image at any size, never bursts |
| [0014](0014-best-copy-ranking.md) | Explainable best-copy ranking |
| [0015](0015-photo-classifier.md) | What counts as a photo: probe-time classifier |
| [0016](0016-thumbnail-store.md) | Thumbnails in a content-addressed SQLite store; embedded previews first |
| [0017](0017-format-support.md) | Formats: JPEG/PNG/TIFF/WebP/GIF native, RAW via rawler, HEIC via libheif, video metadata native, poster frames via ffmpeg |
| [0018](0018-virtualized-gallery-grid.md) | Virtualized gallery grid with a full ID index and a texture LRU |
| [0019](0019-progress-as-coalesced-snapshots.md) | Progress as coalesced snapshots, not per-file events |
| [0020](0020-llm-provider-layer.md) | Own LLM vision provider layer; LM Studio default |
| [0021](0021-llm-advisory-and-private.md) | LLM output is advisory; local by default |
| [0022](0022-export-layout-and-sidecars.md) | Copy-only export: layout, verification, sidecars, manifest |
| [0023](0023-disposition-ledger.md) | Disposition ledger and completion reports |
| [0024](0024-reversible-quarantine-cleanup.md) | Cleanup by reversible quarantine (later phase) |
| [0025](0025-testing-strategy-and-ground-truth-corpus.md) | Testing strategy and a synthetic ground-truth corpus |
| [0026](0026-performance-budgets.md) | Performance budgets as acceptance criteria |
| [0027](0027-service-facade-and-headless-cli.md) | Service facade and a headless CLI as verification surface |
| [0028](0028-design-tokens-and-theme.md) | Design tokens and a photo-first dark theme |
| [0029](0029-no-telemetry.md) | No telemetry |
| [0030](0030-release-packaging.md) | Installers built by GitHub Actions with cargo-packager |
| [0031](0031-secrets-in-os-keychain.md) | API keys in the OS keychain |
| [0032](0032-x86-64-v2-baseline.md) | x86-64-v2 CPU baseline |
| [0033](0033-user-separation-of-group-members.md) | Users can split members out of a duplicate group |
| [0034](0034-quarantined-disposition.md) | A `quarantined` disposition |
| [0035](0035-burst-protection-in-grouping.md) | Stricter capture-time rule for derivative edges (burst protection) |
| [0036](0036-previews-for-llm-and-component-budgets.md) | LLM previews and component budgets |
| [0037](0037-raw-jpeg-pairs-exempt-from-two-originals-rule.md) | RAW+JPEG pairs are exempt from the two-camera-originals rule |
| [0038](0038-no-overwrite-rename.md) | No-overwrite atomic rename for export (rustix) |
| [0039](0039-contradictions-are-group-level-cannot-link-constraints.md) | Contradictions are group-level cannot-link constraints |
| [0040](0040-post-rename-verification-and-suspect-ledger-entries.md) | Post-rename verification and `suspect` ledger entries |
| [0041](0041-exclusive-catalog-owner-lock.md) | One owner process per catalog: an exclusive OS lock |
| [0042](0042-interim-json-review-stores.md) | Interim JSON stores for review state and AI corrections |
| [0043](0043-group-capture-date-for-export-filing.md) | Export files a keeper by the best capture date its duplicate group knows |
| [0044](0044-export-replan-trusts-the-ledger.md) | An export re-plan trusts the ledger: size and modification time, no re-hash (budget amended by 0050) |
| [0045](0045-sidecars-in-the-export-ledger.md) | XMP sidecars have export ledger rows |
| [0046](0046-library-copies-changed-by-other-apps.md) | A library copy changed by another app stays the export of its photo |
| [0047](0047-hosted-consent-bound-to-provider-and-host.md) | Hosted AI consent is bound to a provider and a host; no redirects |
| [0048](0048-consent-binds-the-scheme-hosted-needs-https.md) | Hosted consent binds the scheme; hosted providers need HTTPS (extends 0047) |
| [0049](0049-settings-file-ownership-and-external-edits.md) | The running app owns `settings.toml`; external consent withdrawals win (extends 0047) |
| [0050](0050-export-replan-budget-with-sidecar-rows.md) | The export re-plan budget with sidecar ledger rows: 800 ms (amends 0044) |
| [0051](0051-reclassification-from-stored-probe-facts.md) | Re-classification from stored probe facts (catalog migration 13) |
| [0052](0052-hidden-folders-scanned-by-default.md) | Hidden folders are scanned by default |
| [0053](0053-power-source-probe-without-dependencies.md) | Power source probe: platform calls, no dependency |
| [0054](0054-dct-scaled-jpeg-decodes-via-mozjpeg.md) | DCT-scaled JPEG decodes via mozjpeg (libjpeg-turbo core, plain C; amends 0017) |
| [0055](0055-corrupt-jpegs-fall-back-to-jpeg-decoder.md) | Corrupt or truncated JPEGs leave the mozjpeg path for jpeg-decoder (amends 0054) |
| [0056](0056-progressive-jpeg-coefficient-memory.md) | Progressive JPEG coefficient memory: serialize large decodes, refuse hostile ones |
| [0057](0057-regression-noise-floor.md) | Regressions must also exceed 5% of the budget's bound (amends 0026) |
| [0058](0058-third-party-licence-notices-via-cargo-about.md) | Third-party licence notices generated by cargo-about |
| [0059](0059-release-packages-build-heic-only-with-a-shippable-libheif.md) | Release packages build HEIC only where libheif is found and new enough (amends 0017, 0030) (superseded by 0089) |
| [0060](0060-packages-redistribute-only-what-they-license.md) | Release packages redistribute only what their notices and source offers cover (amends 0058) |
| [0061](0061-cleanup-journal-and-quarantine-moves.md) | Cleanup journal, catalog migration 14 and quarantine moves |
| [0062](0062-quarantine-moves-never-check-then-rename.md) | Quarantine moves never check-then-rename: MoveFileExW, link+unlink or refuse (amends 0061) |
| [0063](0063-cleanup-runs-know-their-source-by-identity.md) | Cleanup runs know their source by identity; quarantined files match by path (migration 15; amends 0061) |
| [0064](0064-durable-cleanup-journal-and-journal-file-reconciliation.md) | The cleanup journal's catalog half is durable; reconciliation reads journal.jsonl and hashes (amends 0061) |
| [0065](0065-one-file-changing-operation-at-a-time.md) | One file-changing operation (scan, export, cleanup) at a time per catalog |
| [0066](0066-quarantined-without-library-copy-is-pending.md) | A quarantined file without a valid library copy is pending; export reads it from quarantine (amends 0034) |
| [0067](0067-excluded-quarantined-files-need-a-library-copy-too.md) | An excluded quarantined file needs a valid library copy too (amends 0066) |
| [0068](0068-narrowed-and-discarded-cleanup-runs.md) | Cleanup plans are narrowed by marking moves unselected and discarded by state; no cleanup row is deleted (migration 16; amends 0061) |
| [0069](0069-capture-dates-from-folder-names.md) | Capture dates from folder names, with honest precision (amends 0022, 0043) |
| [0070](0070-day-of-a-time-instant-in-the-local-zone.md) | The day of a time instant is taken in the recorded offset, else the local zone (amends 0022) |
| [0071](0071-date-logic-version-and-existing-libraries.md) | A date-logic version re-dates catalog rows from stored facts; exported libraries keep their layout (migration 17) |
| [0072](0072-cli-scans-pause-on-battery-and-resume-on-mains.md) | CLI scans pause on battery and resume on mains power (amends 0053) |
| [0073](0073-pinned-appimage-runtime-with-its-own-notice.md) | The AppImage runtime is pinned and has its own notice (amends 0060) |
| [0074](0074-keeper-reasons-compare-against-the-best-different-copy.md) | Keeper reasons compare against the best different copy (amends 0014) |
| [0075](0075-wall-clock-budget-tests-run-alone.md) | Wall-clock budget tests run alone, in a timing pass after the other tests |
| [0076](0076-timing-pass-shares-the-main-build-and-covers-every-crate.md) | The timing pass shares the main pass's build and covers every crate (amends 0075) |
| [0077](0077-appimage-runtime-relinking-sources-attached.md) | The release attaches the AppImage runtime's relinking sources, all byte-stable (amends 0073) |
| [0078](0078-control-latency-compared-by-medians-in-ci.md) | CI compares control latency by the median of five runs, not the best of three (amends 0057) |
| [0079](0079-month-folder-plausibility-against-the-start-of-the-month.md) | A month folder's plausibility check compares against the start of the month (amends 0069) |
| [0080](0080-two-year-range-folders-are-not-month-dates.md) | Folders named for a range of two years are not month dates (amends 0069) |
| [0081](0081-keyed-quicktime-creation-dates-are-wall-clocks.md) | A keyed QuickTime creation date is a wall clock, also at +00:00 (amends 0070) |
| [0082](0082-a-scan-run-remembers-its-analysis-refresh.md) | A scan run remembers its analysis refresh (migration 18; amends 0071) |
| [0083](0083-a-two-year-range-folder-needs-evidence.md) | A folder is read as a range of two years only with text after it, outside its year (amends 0080) |
| [0084](0084-tiff-directories-beyond-the-probe-window.md) | TIFF directories beyond the probe window: from the analysis buffer, else bounded targeted reads (amends 0010) |
| [0085](0085-strip-wise-tiff-decoding.md) | TIFF stills decode strip by strip through the `tiff` crate, averaged down while decoding (amends 0017) |
| [0086](0086-one-pass-analysis-of-large-tiffs.md) | TIFFs above 64 MB are analysed in one sequential pass in their I/O lane (amends 0010, 0011) |
| [0087](0087-tiff-decode-budgets.md) | TIFF decode budgets: 12 MP analysis time and streamed working memory (extends 0026) |
| [0088](0088-tiff-decode-work-cap-and-stop-check.md) | A TIFF decode is capped at 4 GiB of work and checks pause and cancel before every strip or tile (amends 0085, 0086) |
| [0089](0089-heic-through-the-operating-systems-decoder.md) | HEIC through the operating system's decoder; no bundled HEVC decoder (supersedes 0059; amends 0017, 0030) |
| [0090](0090-avif-decoded-by-a-bundled-rav1d.md) | AVIF decoded by a bundled rav1d (amends 0017) |
| [0091](0091-rows-remember-a-missing-decoder.md) | Rows remember a missing decoder; rescans re-decode them (migration 19; amends 0007) |
| [0092](0092-a-group-already-in-the-library-is-not-copied-again.md) | A group already in the library is not copied again when its keeper changes; better copies are offered (amends 0023, 0071) |
| [0093](0093-a-better-copy-not-in-the-library-is-superseded.md) | A better copy not in the library is superseded, not covered: not accounted for, never cleaned up (amends 0092, 0024, 0023) |
| [0094](0094-avif-decoding-as-built-two-frame-contexts-and-a-watchdog.md) | AVIF decoding as built: two frame contexts, panics in rav1d abort, an OBU pre-check, fuzzing and a watchdog (amends 0090) |
| [0095](0095-heic-and-avif-decode-failures-keep-the-file.md) | HEIC and AVIF decode failures keep the file; decode memory is budgeted; libheif's size limit by version (amends 0091, 0089, 0009) |
| [0096](0096-cleanup-keeps-copies-better-than-a-chosen-keeper-and-rechecks-plans.md) | Cleanup keeps copies better than a keeper you chose, and re-checks a stored plan when it runs (amends 0093, 0024) |
| [0097](0097-avif-decodes-hold-their-budget-and-stop-on-cancel.md) | AVIF decodes stop waiting on cancel and hold their memory until their thread ends; the decode budget is FIFO (amends 0094, 0095) |
| [0098](0098-decode-failures-are-retried-when-transient-or-after-a-decoder-change.md) | HEIC and AVIF decode failures are retried when transient or after a decoder change (migration 20; amends 0091, 0095) |
| [0099](0099-cleanup-runs-recheck-when-the-catalog-changes-and-edits-wait.md) | A cleanup run re-checks its files when the catalog changes under it; keeper, group and exclusion edits wait while it runs (amends 0096, 0065) |
| [0100](0100-refused-avif-decodes-use-no-attempt-and-one-decode-budget-per-scanner.md) | A refused AVIF decode uses up no attempt; one decode budget serves every run of a scanner (amends 0098, 0097) |
| [0101](0101-fixture-file-operations-are-test-only.md) | Fixture file operations are test-only: the `scratch` cargo feature and a layering rule (amends 0004) |
| [0102](0102-exclusion-categories.md) | Exclusion categories: one stored filing key per excluded file (migration 21; amends 0015, 0023) |
| [0103](0103-excluded-view-budget.md) | The Excluded view's opening budget: `excluded-view-open` (extends 0026, 0018) |
| [0104](0104-damaged-photos-are-unreadable-and-the-excluded-budget-covers-the-service.md) | Damaged photos are "could not be read"; the Excluded view's search and budget follow what it shows (migration 22; amends 0102, 0103) |
| [0105](0105-recorded-frame-identities-keep-frames-apart.md) | Recorded frame identities keep frames apart; RAW files are camera originals; RAW rows re-read once (migration 23; amends 0035, 0039, 0007) |
| [0106](0106-frame-identity-re-read-covers-same-second-canon-files-and-quarantine.md) | The frame-identity re-read also covers same-second Canon files and files in quarantine (amends 0105) |
| [0107](0107-files-that-record-the-same-frame-are-one-shot.md) | Files that record the same frame at the same time are not "two camera originals" (amends 0105, 0035) |
| [0108](0108-cleanup-and-the-report-wait-for-the-frame-identity-re-read.md) | Cleanup and the report wait for the frame-identity re-read; the re-read is complete or not stamped (amends 0105, 0106, 0024) |
| [0109](0109-placeholders-carry-a-reason-and-a-decoder-generation.md) | Placeholders carry a reason and a decoder generation; damaged stills are catalogued; Fill in previews (migration 24; amends 0055, 0091, 0007, 0016) |
| [0110](0110-gallery-scroll-budget-includes-placeholder-tiles.md) | The gallery scroll budget is measured with 30% placeholder tiles (amends 0026) |
| [0111](0111-video-placeholder-rows-are-marked-from-the-thumbnail-store.md) | Video placeholder rows of older catalogs are marked from the thumbnail store at open (migration 25, `catalog_task`; amends 0109) |
| [0112](0112-file-ids-are-used-only-on-filesystems-that-keep-them.md) | File ids are used only on filesystems that keep them: no file index on FAT/exFAT, FAT whole-hour shifts unchanged, `ids=` in the device hint (amends 0007) |
| [0113](0113-previews-are-converted-to-srgb-hashes-are-not.md) | Previews are converted to sRGB; hashes are not: colour space from ICC, DNG, R03 or the Canon note, `moxcms`, migration 26 and a one-time re-check of `_` files (amends 0016, 0012) |
| [0114](0114-videos-wait-for-a-poster-frame-tool-and-failed-posters-are-recorded.md) | Videos wait for a poster-frame tool like stills wait for a decoder; failed posters are recorded (`poster_failed`), poster-only work, the tool resolved per run (amends 0109, 0111, 0017) |
| [0115](0115-a-raw-file-cut-short-is-damaged-and-damaged-files-are-counted.md) | A RAW file cut short is damaged; damaged files are counted and flagged; cleanup keeps them (amends 0109, 0023, 0024) |
| [0116](0116-fuseblk-is-classified-by-its-device-and-fat-shifts-reach-26-hours.md) | A `fuseblk` mount is classified by its device's filesystem (ntfs-3g keeps ids); FAT whole-hour shifts reach 26 h (amends 0112) |
| [0117](0117-raw-rows-with-previews-are-checked-once-for-a-cut-and-cleanup-checks-again.md) | RAW rows with previews are checked once for a cut (`META_LOGIC_VERSION` 2, directory reads only), and cleanup checks a RAW again before a move (amends 0115, 0105, 0024) |
| [0118](0118-the-colour-re-check-reads-a-raw-preview-only-and-trusts-the-fingerprint.md) | The colour re-check reads a RAW's preview only and trusts the stat fingerprint; honest byte budget; `unconverted:` colour state; the hash upgrade skips converted thumbnails (amends 0113) |
| [0119](0119-the-colour-re-check-trusts-a-raw-preview-only-by-its-hashes.md) | The colour re-check trusts a RAW preview only when its unconverted hashes match the row's; a hash-version change re-analyses only converted rows (`upgrade_hashes` first); stamps never mark a converted copy down; each byte read once and budgeted (amends 0118, 0113) |
| [0120](0120-poster-frame-calls-share-one-limit-and-only-a-frameless-file-is-recorded-as-failed.md) | Poster-frame calls share one limit (poster items and analysis); up to two calls per video; only a file the tool could not read is recorded as failed (offline, changed, timeout leave it waiting; a tool that cannot start is no tool); the replace rule in one statement; the dialog states the reason once (amends 0114, 0109) |
| [0121](0121-sources-are-registered-at-constant-cost-and-the-first-scan-records-their-fingerprint.md) | Sources are registered at constant cost (no walk, no read); the first completed scan records the total size and the fingerprint from the catalog, sampling identified files; re-linking a source without one (amends 0006) |
| [0122](0122-the-catalog-keeps-its-write-ahead-log-small.md) | The catalog keeps its write-ahead log small: `journal_size_limit` 64 MiB, TRUNCATE checkpoints at run end and shutdown, a delayed background fold-and-truncate at open of a log over 8 MiB or after a migration (amends 0005) |
| [0123](0123-the-idle-memory-budget-is-320-mb.md) | The idle-memory budget is 320 MB (supersedes the idle-RSS bound of 0026) |
| [0124](0124-update-checks-with-consent.md) | Update checks with consent: asked once, `updates.mode`, one signed manifest GET from GitHub Releases after 60 s and at most daily, nothing about the user (amends 0029; 0131: two GETs on the beta channel) |
| [0125](0125-signed-update-manifest-and-key.md) | Updates are trusted only through a minisign-signed manifest envelope: versions only move forward, two built-in key slots, the key in a protected `release-signing` environment (0131: the beta channel also takes pre-releases) |
| [0126](0126-updates-install-per-package-kind-with-rollback.md) | Updates install after exit, per package kind (AppImage, macOS bundle, per-user NSIS; `.deb` and archives notify), through the installed CLI as helper, keeping the previous version, with trial starts and a catalog-guarded rollback |
| [0127](0127-ps-update-crate.md) | A `ps-update` I/O crate: blocking `ureq` HTTPS, `minisign-verify`, no tokio, no UI dependency; `PHOTOSQUIRREL_RELEASE_BUILD` marks release builds |
| [0128](0128-macos-packages-signed-and-notarized-in-a-job-that-compiles-nothing.md) | macOS packages are Developer ID signed, notarized and stapled in a `sign-macos` job that compiles nothing (protected `macos_signing` environment), verified by a secret-free job that pins the Team ID (amends 0030) |
| [0129](0129-windows-packages-authenticode-signed.md) | Windows packages are Authenticode signed in jobs that compile nothing, behind one provider script; the updater checks the installer's signer (amends 0030) (proposed) |
| [0130](0130-opt-in-anonymous-telemetry.md) | Opt-in anonymous telemetry: health reports and crash reports are separate choices, off by default, with a fixed public schema; no address, no reports; asked once with no default (amends 0029) |
| [0131](0131-staged-rollout-in-the-signed-manifest.md) | A release is rolled out in steps by fields of the signed manifest, with channels for dark deploys and no server (amends 0124 and 0125) |
| [0132](0132-the-job-that-holds-the-update-key-compiles-nothing.md) | The job that holds the update key compiles nothing: a secret-free job writes the manifest text, the stock `minisign` and one script sign it (amends 0125) |
| [0133](0133-the-review-list-keeps-its-loaded-groups-in-memory.md) | The review list keeps its loaded groups in memory and a reload re-filters them; the insight stamp recounts results only when they changed; budget `duplicates-list-reload` |
| [0134](0134-videos-play-in-the-system-player.md) | Videos play in the system's default player (Open in player); no in-app playback for now |
| [0135](0135-similar-shots-are-stacked-and-the-sharpest-is-picked.md) | Similar shots are stacked by capture time and a looser look (user thresholds), computed from stored data and never changing groups; the sharpest, least clipped shot is each stack's pick; picks-only export is opt-in and `not picked` is never cleaned up |
| [0136](0136-offline-sources-are-rechecked-on-request-and-on-focus.md) | Offline sources are re-checked on request and on window focus, never on a timer; each root check is bounded to 5 s |
| [0137](0137-ps-telemetry-crate.md) | A `ps-telemetry` I/O crate holds the report schema, the queue, the sender and the crash capture (amends 0127's boundary rules for reports) |
| [0138](0138-crash-reports-use-the-projects-own-collector.md) | Crash reports go to the project's own collector in a fixed format; symbols are kept outside the packages (owner may overturn) |
| [0139](0139-volumes-are-identified-by-system-calls-on-macos-and-windows.md) | Volumes are identified by system calls on macOS (`statfs`, `getattrlist`, I/O registry) and Windows (volume serial number as UUID); no helper program; label and last-seen time in the device hint; the root check says "another volume" (builds on 0006, 0136) |
| [0140](0140-export-reads-an-identical-online-copy-when-the-keepers-source-is-offline.md) | Export reads a byte-identical online copy (same full content identity, never a sampled one) when the keeper's source is offline; the keeper, ranking and dispositions are unchanged; sets stay whole; unavailable files name the drives to connect (amends 0022; builds on 0011, 0092, 0139) |
| [0143](0143-the-drive-summary-counts-photos-by-their-bytes.md) | The drive summary counts a source's photos by full content identity (a resized version elsewhere is not a copy; folders of one volume are one drive); "in the library" follows the completion report; "safe to wipe" only when every photo is in the library, with a separate weaker statement for byte-identical copies on other drives; computed from the catalog, budget `drive-summary` (builds on 0011, 0023, 0139, 0140) |
| [0144](0144-a-byte-identical-file-takes-over-the-catalogued-analysis.md) | A file whose full content identity is already catalogued by a complete, current row with real pixels takes that row's perceptual hashes and the stored preview (a video its poster frame) instead of being decoded; metadata, dates and class stay the file's own; sampled identities never; shot-quality scores are per content; budget `rescan-identical-backup` (builds on 0010, 0011, 0016, 0109, 0113) |
| [0147](0147-io-lanes-are-per-volume.md) | I/O lanes are per volume: sources with the same volume UUID share one lane and are read one after the other; a source without an identity keeps its own lane (amends 0009; builds on 0139) |
| [0153](0153-a-png-decode-honours-pause-and-cancel.md) | A PNG decode asks its stop check every 16 rows (rows through the `png` crate, pixels through `image`'s own conversions; interlaced and animated PNGs stay one call); a RAW's embedded JPEG too; a pause or cancel wakes a reader waiting for a buffer slot (amends 0017; builds on 0008, 0009) |
