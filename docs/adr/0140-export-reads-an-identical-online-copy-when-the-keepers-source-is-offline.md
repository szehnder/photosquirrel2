# 0140. Export reads a byte-identical online copy when the keeper's source is offline

- Status: accepted
- Date: 2026-12-23
- Deciders: maintainers

## Context
The plan lists a keeper on an offline source as unavailable and skips its whole unit (ADR-0022, export spec "Offline
sources deferred"). The unit is built from the group's keeper set only; the other members are carried for provenance
and for ADR-0092. Ranking has no availability signal, and must not get one: which copy is best does not depend on
which drive is plugged in today, and a keeper that moved with the cables would move filing dates, names and reasons
with it. So a photo whose best copy sits on an unplugged drive stayed pending although the very same bytes were on a
connected drive. With drives that come and go this is the usual case, not the exception.

## Decision
- **At plan time, per file.** When a keeper-set file's source is offline, the plan reads another member of the same
  group whose **full** content identity (BLAKE3 of the whole file, ADR-0011) equals the keeper file's and whose
  source is online. The keeper, the group, its reasons and the ranking are untouched.
- **Sampled identities never substitute.** A file over 256 MB has a sampled identity; equal sampled identities are
  not proof of equal bytes, and the catalog records no full hash of a source file (the ledger records the full hash
  of library copies only). Such a keeper stays unavailable until its own drive is connected.
- **What is the keeper's and what is the copy's.** The library name, the dated folder, the modification time set on
  the library copy, the sidecar content and the keeper reasons are the keeper's, so the library is the same
  whichever identical copy supplied the bytes. The path read, the ledger row's file and the manifest's `file_id`
  and `source_path` are the copy's; the manifest line also names the keeper it was read for (`instead_of`).
- **Sets stay whole.** Each file of a bundle (a RAW+JPEG keeper set, a Live Photo still and its video) finds its own
  copy independently, possibly on different drives; when any file of the bundle has neither its own source online
  nor an identical online copy, the whole bundle stays unavailable, as before. Half a pair is never exported because
  of availability.
- **Which copy.** The first such member in the group's catalogued order, a copy at its own path before one in a
  quarantine folder (read from there, read-only, as ADR-0066 does for keepers).
- **Verification is unchanged.** The copy is streamed through BLAKE3 and must equal the keeper's content identity
  (ADR-0022); a copy that changed since it was scanned fails that file and nothing appears in the library.
- **Dispositions are unchanged** (ADR-0023): they are derived by content. The keeper's content has a valid library
  copy, so the keeper is exported and the copy that was read is covered, exactly as if the keeper had been read.
  Both are byte-identical to the library copy and cleanup re-hashes each before a move (ADR-0024).
- **Upgrades too.** A better copy (ADR-0092) whose source is offline is read from an identical online copy by the
  same rule when the user upgrades.
- **An unavailable file names the drives.** It carries the volume label of the keeper's source (ADR-0139) and the
  offline sources that hold a byte-identical copy: connecting any one of them makes it exportable.

## Alternatives considered
- **An availability term in the ranking** — the keeper would change when a drive is unplugged; reasons, names and
  filing dates would follow the cables, and a later export would see a "keeper change" (ADR-0092) for nothing.
- **Substituting in the service's input** (make the online copy the unit's file) — the planner, the sidecar and the
  manifest would no longer know the keeper, and names and dates would be the copy's.
- **Accepting equal sampled identities with equal size** — three 4 MB samples of a multi-gigabyte video are not its
  bytes. The copy protocol would verify the sampled identity of whatever was read and record it as the keeper.
- **Reading any member when the keeper is offline (a resized copy)** — that is exporting a lesser copy; ADR-0092
  and ADR-0093 exist to prevent it.
- **Splitting a set** (export the JPEG now, the RAW later) — the pair's shared stem and sidecar would be decided
  twice, and the plan already completes partial sets only for files it could read.

## Consequences
A second export after the offline drive returns copies nothing: the keeper's content is in the ledger. The ledger's
file id can name a file that is not in the keeper set; nothing derives from it (dispositions go by content). The
manifest gains one optional field. Large videos gain nothing from this decision. A keeper that is offline and
already exported is still listed as unavailable when it has no identical online copy (unchanged; nothing needs
reading for it, a later change may stop listing it).

## Revisit when
The catalog records a full hash for files with sampled identities (then they can substitute), or users ask to export
the best *available* copy of a group whose identical copies are all offline (a different decision: a lesser copy in
the library, to be upgraded later through ADR-0092).
