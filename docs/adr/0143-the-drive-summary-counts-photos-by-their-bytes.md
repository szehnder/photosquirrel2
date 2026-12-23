# 0143. The drive summary counts photos by their bytes; "safe to wipe" needs the library

- Status: accepted
- Date: 2026-12-23
- Deciders: maintainers

## Context
The owner's question for every old drive is: what on it exists nowhere else, what also exists on which other drives,
what is already in the library, and may it be wiped. The completion report (ADR-0023) answers a different question
(is every file accounted for by an export), needs an export first and never looks across sources.

Two notions of "the same photo" exist in the catalog. The content identity (ADR-0011) is the same bytes. The
duplicate group (ADR-0013) is the same image at any size: an original, its resized copy and a thumbnail are one
group. For "may I wipe this drive" they give opposite answers when the drive holds the original and another drive
holds a 1600-pixel copy.

Sources are folders, not drives: two folders of one disk are two sources (ADR-0006), and every platform records a
volume UUID for them (ADR-0139).

## Decision
- A source's photos are counted **by full content identity**, once per distinct content among its present,
  examined, not excluded files. Another source holds a photo only when it has a present file with the same full
  identity. A file with a sampled identity (over 256 MB) is never a copy of another file. Another version of the
  photo on another source (a member of its duplicate group with other bytes) is reported beside the "only on this
  drive" figure, with how often it is the group's best copy, and never counts as a copy.
- **In the library** is what the completion report calls exported or covered for the library used last: the photo's
  own bytes, or the best copy of its duplicate group, by a `done` ledger row whose copy is in the library folder with
  its recorded size. A member that ranks above a keeper the user chose (ADR-0096) is not in the library; superseded
  and not-picked files are not. When the library folder is not reachable nothing counts.
- A **drive** is a volume: sources with the same volume UUID are folders of one drive, and a copy in another folder
  of the same drive is not "elsewhere". A source without a volume identity is a drive of its own.
- **"Safe to wipe"** is said only when a completed scan covered the source, none of its files is unexamined,
  unreadable or waiting for the frame-identity re-read (ADR-0108), and every photo is in the library. A **separate,
  weaker statement** is made when the photos outside the library all have byte-identical copies on other drives: it
  names the fewest such sources (a greedy cover), says which are offline, and reads "safe to wipe only while those
  copies are kept". Everything else names what stands against wiping. Excluded files never stand against it.
- The summary is **computed from the catalog** in one pass over the files, groups and ledger (the pure
  `ps_export::summarize_drives` over `derive_dispositions`' output). No source is read, nothing is stored, no
  migration or index is added. The Library's "Only on this drive" is an item set from the same pass (ADR-0018).
- New budget `drive-summary`: the catalog part on 1M files in three sources with 100,000 groups and a
  180,000-row ledger, median of 3, at most 5 s. Measured on the development Mac (release, other builds running):
  2.2 to 2.8 s, of which 0.9 s reads the file rows and groups, 0.2 s derives the dispositions, 0.15 s is the summary
  itself and the rest finds the rows waiting for a rescan (every analysed row of the synthetic catalog is one).

## Alternatives considered
- **Count by duplicate group** — "this photo exists elsewhere" would be true for a thumbnail of it. The owner would
  wipe originals. Kept as information only.
- **Treat a better copy on another drive as a copy** — arguably nothing is lost when the other drive has the
  original and this one a resized version. But "better" is the ranking's judgement (ADR-0014), the other drive is
  not in hand and may be offline, and one wrong rank loses the only full-quality file. On the library side the same
  judgement is already relied on by cleanup, with a verified copy; there it counts.
- **Trust the ledger without looking at the library** — a ledger row outlives a library copy someone deleted. The
  check is one stat per copy, on the library, not on a source.
- **SQL aggregates per source** — "only here" is an anti-join of the file table with itself on the content
  identity; with the existing partial index it is feasible, but the library standing needs the disposition rules,
  which live in one Rust function on purpose (ADR-0023).
- **Store the summary** — it would need a migration and invalidation on every scan, export and regroup. A pass of a
  few seconds per million files, off the interface thread, does not need it.

## Consequences
- The answer exists before any export, for offline drives too, and is as old as each source's last scan; the
  breakdown says so.
- A drive full of resized copies reads "only on this drive": conservative, with the count of other versions beside it.
- Two partitions of one disk are two drives (ADR-0147's limit); a network share without a volume identity is its own.
- The pass reads every file row with all its columns, as the completion report does. A narrower read would help
  both; it is not done here.
- The Library gains a filter that only the Sources view sets; picking it inside the Library belongs to
  `library-filters`.

## Revisit when
The catalog records a full hash for files over 256 MB (they could then be copies), a physical-disk identity
exists, or the pass is measured above its budget on a real catalog.
