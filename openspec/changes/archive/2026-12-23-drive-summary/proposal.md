# Proposal

## Why

For every old drive the owner asks the same four things: what on this drive exists nowhere else, what also exists on
which other drives (connected or not), what is already in the library, and may this drive be wiped. Today the only
answer is the Reports view, which needs an export first and says nothing about other drives. The catalog already
holds everything the answer needs: the content identity of every file, the duplicate groups and the export ledger.

## What Changes

- Every source gets a **drive summary**, computed from the catalog without reading a source: its photos (each
  counted once, by content identity) with their bytes, split into in the library, only on this drive, and also on
  each other source; excluded clutter, files not examined yet, unreadable files and files gone since the scan are
  counted apart.
- "The same photo" for this purpose is **the same bytes** (ADR-0143). A resized or re-saved version on another
  source is not a copy and is reported only as information. Another folder of the same drive is not "elsewhere". A
  file identified by samples is never a copy of another file.
- "In the library" is what the completion report calls exported or covered: the photo's own bytes, or the best copy
  of its duplicate group, with a ledger entry whose library copy is still there.
- **Safe to wipe** is said only when every photo on the source is in the library. A separate, weaker statement names
  the other sources that hold byte-identical copies of the photos that are not in the library. Otherwise the summary
  says what stands against it. A source no scan has finished on, or with files not examined, is never called safe.
- `sources summary [SOURCE]`, with `--json`.
- Sources view: a summary line per source and a Details breakdown; "Show the N photos only on this drive" opens the
  Library on exactly those photos (a new "Only on this drive" filter chip).
- Budget `drive-summary` on 1M files.

## Out of scope

- Any catalog format change or index (the summary reads what is there).
- The Library's date, source and folder filter controls (change `library-filters`, another branch): the Library
  gains only the "Only on this drive" chip, set from the Sources view. A control to pick it inside the Library, and
  remembering it, follow there.
- Wiping, deleting or cleaning anything: the summary only states. Cleanup stays the quarantine of ADR-0024.
- Re-reading sources or other drives to confirm their copies; hashing library copies (the report's Verify does).
- A physical-disk identity: two partitions of one disk are two drives here (ADR-0147's limit).
- A drive-to-drive matrix view; the summary names the other sources per source.

## Impact

Capabilities: `sources`, `cli`, `gallery`, `completion-report`, `performance-budgets`. Crates: `ps-export`
(the pure summary), `ps-service` (facade, texts, the Library restriction), `ps-model` (the gallery query),
`photosquirrel-cli`, `ui-workspace`. Depends on ADR-0004 (sources are read-only), ADR-0006 and ADR-0139 (volume
identity), ADR-0011 (content identity), ADR-0013 (groups), ADR-0018 (ID lists), ADR-0023 (dispositions), ADR-0026
(budgets), ADR-0027 (CLI), ADR-0096 (chosen keepers), ADR-0108 (rescan needed), ADR-0140 (byte-identical copies).
New: ADR-0143.
