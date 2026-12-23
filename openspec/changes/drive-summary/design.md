# Design

## Context

- `ps_export::derive_dispositions` is the single implementation of the ADR-0023 rules; the service feeds it every
  catalogued file, the duplicate groups and one library's ledger with a check of each library copy.
- Every analysed file has a content identity (ADR-0011); sources record a volume UUID (ADR-0139).
- The gallery restricts an ID list to an item set for the AI and disposition filters (ADR-0018).

## Goals / Non-Goals

**Goals:** answer the four questions per source before any export; say "safe to wipe" only when it holds; no source
read; no catalog change.
**Non-Goals:** see the proposal's Out of scope.

## Decisions

### D1. The same photo is the same bytes (ADR-0143)
A photo of a source is a distinct full content identity among its present, examined, not excluded files. Another
source holds it when it has a present file with the same full identity. Sampled identities never match (ADR-0140
made the same choice for export). Duplicate groups are not used to find copies on other sources: a group joins
"the same image at any size" (ADR-0013), and a smaller version is not a substitute for an original.

### D2. "In the library" follows the completion report (ADR-0023, ADR-0096)
A photo is in the library when one of its files is exported, or covered and not better than a keeper the user chose.
Quarantined files count as what they were before the move. Superseded, not picked and pending files are not in the
library. The summary and the report therefore never disagree, and a drive called safe holds nothing cleanup would
refuse to move for being unaccounted.

### D3. A drive is a volume (ADR-0139, ADR-0143)
Sources with the same volume UUID are folders of one drive: a copy in another folder of the same drive is listed
(`same_drive`) but is not "elsewhere". A source without a volume identity is a drive of its own.

### D4. The verdict (ADR-0143)
`InLibrary` when nothing stands against it and no photo is outside the library; `OnOtherSources { sources }`
when the photos outside the library all have identical copies on other drives (the sources named are a greedy
smallest cover); `NoPhotos`; else `NotSafe` with its blockers: not scanned, only here, not examined, unreadable,
rescan needed (ADR-0108). The texts say "Safe to wipe" only for `InLibrary`; the weaker statement says "Safe to
wipe only while those copies are kept" and names the drives.

### D5. One pass, in the export crate; texts in the service (ADR-0003, ADR-0027)
`ps_export::summarize_drives` is pure over files, dispositions, groups and per-source state: it sorts one record per
present file with an identity by (content, source) and walks the runs. `ps_service::drive_summary` loads the
inputs, checks the library copies as the report does (existence and size; an unreachable library counts nothing),
names the sources and writes the headline and breakdown the CLI and the app both show.

### D6. The Library link is an item set (ADR-0018)
`GalleryQuery::only_on` restricts the list to the files of the source's "only here" photos, like the disposition
filter. The filter bar shows a removable chip. No catalog query changes.

### D7. Budget (ADR-0026, ADR-0143)
`drive-summary`: the catalog part on 1M files, three sources, 100,000 groups and a 180,000-row ledger.

## Risks / Trade-offs

- The summary is as old as the last scan of each source; it says so. It cannot know a copy on another drive was
  deleted since.
- Counting by bytes makes a drive of resized copies look "only here". That is the conservative side; the breakdown
  says how many have another version elsewhere and for how many that version is the better one.
- The pass reads every file row (about 2.4 s per million on the development Mac under load). It runs off the
  interface thread and only when the Sources view opens, on Refresh and when a scan ends.

## Verification

```
cargo test -p ps-export --lib summary
cargo test -p ps-service --test drive_summary -- --test-threads=4
cargo test -p photosquirrel-cli --test cli -- sources_summary --test-threads=4
cargo test -p ui-workspace --test scan_dashboard -- drive_summary only_on_this_drive --test-threads=4
cargo xtask bench --check --only drive-summary
openspec validate drive-summary --strict && cargo xtask spec-coverage
```
