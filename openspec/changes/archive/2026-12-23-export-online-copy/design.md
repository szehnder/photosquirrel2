# Design

## Context

- `ps_export::plan` walks bundles of units. After the ADR-0092 cover check it looks for a keeper-set file whose
  source is not online and, finding one, lists every file of the bundle as unavailable and moves on.
- The service builds a unit from the group's keeper set; every member is also a `CopyRef` (file, source, path,
  catalog identity) for provenance and covering. Nothing is read to know a member's identity.
- The copy protocol streams the source through BLAKE3 and compares with the planned content identity; a full identity
  must equal the streamed hash (ADR-0022).
- Dispositions are derived by content from the ledger and the library (ADR-0023); no rule reads the ledger's file id.
- Sources carry a volume label in their device hint since ADR-0139.

## Goals / Non-Goals

**Goals:** a group with an identical online copy exports now; the plan is honest about what is read; an unavailable
file says what to connect; nothing about keepers, ranking, dispositions or the copy protocol changes.
**Non-Goals:** see the proposal's Out of scope.

## Decisions

### D1. Substitute at plan time, per keeper-set file (ADR-0140)
A helper resolves where each file of a bundle is read from: the file itself when its source is online, else the first
`CopyRef` of the same unit with another file id, an equal content identity of kind *full*, and an online source (one
not in a quarantine folder first). The lookup runs only for files on offline sources and walks one unit's copies, so
the all-exported re-plan (`export-replan-50k`, ADR-0050) does no extra work.

### D2. Sampled identities are not substituted (ADR-0140, ADR-0011)
Equality of sampled identities is not byte identity and no full hash of a source file is recorded. The kind check is
on the keeper file's identity; `ContentId` equality includes the kind, so a sampled copy never matches a full one.

### D3. The planned file is the copy read; the rest is the keeper's (ADR-0140)
`PlannedFile::file`, `source` and `source_path` name the copy read, so the executor needs no change to record the
file actually read in the ledger and the manifest. Target name, folder, date origin and the modification time set on
the library copy come from the keeper file. `PlannedFile::instead_of` names the keeper file (id, source, its name
and volume label, path) and is absent otherwise; `PlanTotals::substituted` counts them. The manifest record gains
the optional `instead_of` (the keeper's path).

### D4. Sets stay whole (ADR-0140, ADR-0014, ADR-0037)
Resolution is per file; when any file of the bundle resolves to nothing the bundle is unavailable as before. A file
of such a bundle that could be read is marked `readable` so that summaries do not name its (online) source as a
drive to connect.

### D5. Unavailable files name drives (ADR-0139)
`SourceInfo` gains the volume label. `Unavailable` gains the label of the keeper's source and `also_on`: the
offline sources holding a byte-identical copy (full identities only). `Plan::drives_to_connect` sums, per drive, the
unavailable files it would make readable; the CLI and the Export view print it as `"Backup 2014" (drive-b)`.

### D6. Upgrades (ADR-0092)
The upgrade branch used the same offline test; it uses the same resolution. Cover detection is untouched: members
with the keeper's content are not "earlier copies" (they never were).

### D7. Dispositions and cleanup: no code change (ADR-0023, ADR-0024, ADR-0093, ADR-0096)
After a substituted export the keeper's content has a valid library copy: the keeper is exported, the copy read is
covered, both with the library path. A member better than a chosen keeper (ADR-0096) has other content and is never
a substitute. Cleanup re-hashes a file and confirms its library copy by hash before each move. Tests pin this.

### D8. Duplicates shows offline copies
The review detail's member card gains `offline` (the source's recorded status; no file system access from the
review) and the source's volume label. A member card shows an "Offline" chip; the keeper tile shows
"Offline · connect <drive>" beside the Keeper chip.

## Risks / Trade-offs

- A copy that changed since its scan fails verification at export time, not at plan time. The file is reported as
  failed and stays pending, as for any changed source.
- The plan depends on which drives are online when it is made; it always did.

## Verification

```
cargo test -p ps-export --test online_copy -- --test-threads=4
cargo test -p ps-export --test budgets replan_50k -- --ignored   # or: cargo xtask bench --only export-replan-50k
cargo test -p ps-service --test online_copy -- --test-threads=4
cargo test -p photosquirrel-cli --test cli online_copy -- --test-threads=4
cargo test -p ui-workspace --test export_reports --test duplicates -- --test-threads=4
openspec validate export-online-copy --strict && cargo xtask spec-coverage
```
