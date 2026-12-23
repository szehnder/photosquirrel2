# Proposal

## Why

An export plan lists a keeper whose source is offline as unavailable and skips its group. The group's other members
are only carried for provenance, so a photo whose best copy is on an unplugged drive stays pending even when a
byte-identical copy is on a drive that is connected right now. People with several backup drives rarely have all of
them plugged in at once; exact duplicates across drives are what the application is for. The plan also only says
"offline: <folder name>", not which drive to connect, and the Duplicates view does not show at all that a copy or
the keeper is on a drive that is not connected.

## What Changes

- When a keeper-set file's source is offline and another member of its group with the same full content identity is
  on an online source, the plan copies from that member. The keeper, the group, its reasons, the library name, the
  dated folder and the file time of the library copy stay the keeper's.
- The plan says which copy is read and why: per planned file (`instead_of`), as a total, in the Export view's plan
  summary, in the CLI dry run and in `--json`. The manifest line names the copy read and the keeper.
- The ledger records the file actually read. The copy-verify-rename protocol and the hash check are unchanged.
- Files with a sampled identity (over 256 MB) are never substituted.
- A RAW+JPEG keeper set and a Live Photo pair stay whole: each file may be read from its own identical copy, and when
  one file has none the whole set stays unavailable.
- A better copy offered for an upgrade (ADR-0092) is read from an identical online copy the same way.
- An unavailable file names the drive to connect: the volume label of its source and the offline sources that hold
  an identical copy.
- Duplicates: member cards and the keeper show when their source is offline, with the drive's label.

## Out of scope

- Exporting a lesser (resized, recompressed) copy because the keeper is offline.
- Any availability signal in the ranking; changing a keeper.
- Substituting files with sampled identities, or recording full hashes for them.
- Stopping to list an offline keeper that is already exported and has no identical online copy as unavailable.
- Cleanup rules. Dispositions are derived by content as before; the scenarios here only pin what they give.
- Any catalog format change.

## Impact

Capabilities: `export`, `best-copy`, `duplicate-review`, `completion-report`. Crates: `ps-export` (input, plan,
manifest), `ps-service` (export input, review cards), `photosquirrel-cli` (dry run, run), `ui-workspace` (plan
summary, Duplicates). Depends on ADR-0004 (read-only sources), ADR-0011 (content identity), ADR-0014 and ADR-0037
(keeper sets), ADR-0022 (verified copy, manifest), ADR-0023 (derived dispositions), ADR-0024 (cleanup re-verifies),
ADR-0044 (re-plans trust the ledger), ADR-0050 (`export-replan-50k`), ADR-0066 (reading from quarantine), ADR-0092,
ADR-0093 and ADR-0096 (better copies), ADR-0136 and ADR-0139 (offline sources, volume labels). New: ADR-0140.
