# 0144. A byte-identical file takes over the catalogued analysis instead of being decoded

- Status: accepted
- Date: 2026-12-23
- Deciders: maintainers

## Context
Backup drives are mostly copies of files the catalog has already analysed on another source. The analysis step
(ADR-0010) reads each file once, computes its content identity, decodes it, computes the perceptual hashes and
encodes a thumbnail. Thumbnails are stored per content identity (ADR-0016) and stored pixels are never replaced
(ADR-0120), so for a copy the thumbnail is encoded and then dropped; the hashes are those of the first copy again.

Measured on the development Mac (release, 17 workers, warm cache), scanning 2,000 paths that are byte copies of 50
already scanned 12 MP JPEGs: 3.31 s, 1.65 ms of wall time per file, 604 files per second, nearly all of it decode.

What must not be shared between two files with the same bytes is whatever depends on where the file lies: its
capture date when it comes from a folder name or the file time (ADR-0069), and its class (path rules, ADR-0015).

## Decision
- After the read, when the file's content identity is **full**, the analysis asks the catalog for a donor: a row
  with the same digest and a full identity that is `thumbed`, has no `decoder_missing` (ADR-0091), no
  `decode_failure` (ADR-0098) and no placeholder stamp (ADR-0109), whose `colour` is the asking file's own colour
  space as its own probe read it (ADR-0113), and which, for a still, holds perceptual hashes of the current version
  (ADR-0012) or, for a video, none. The thumbnail store must hold pixels for the content, of the file's kind.
- With a donor, the file gets the donor's hashes, nothing is decoded, nothing is written to the thumbnail store, and
  the poster-frame tool is not called. Without one, the file is analysed exactly as before.
- **The metadata is not copied.** It is extracted from the file's own bytes, which are in memory, with its own path
  and file time, by the code every file goes through. Folder dates and file-time dates therefore stay per file, and
  a donor whose metadata or date rules are out of date (ADR-0071, ADR-0105, ADR-0117) is still a valid donor. The
  class and its facts come from the file's own probe, as before.
- A sampled identity (a file over 256 MB) never gives or takes an analysis.
- Decoder generations are not compared: a generation only re-queues placeholders (ADR-0109), and a row with a
  placeholder is never a donor.
- The end-of-scan shot-quality pass (ADR-0135) copies the score of a file with the same content at the current
  score version instead of decoding the shared thumbnail again.
- The run summary counts the files that took over an analysis (`reused`). An engine option turns the reuse off;
  the `scan-analysis-12mp` budget uses it, because its 2,000 paths are 50 contents and it measures the decode.
- New budget `rescan-identical-backup`: wall time per file of that scan, regroup and shot-quality pass included,
  median of 3, at most 1 ms. Measured 0.14 ms per file (7,200 files per second), 12 times the decoded scan.

## Alternatives considered
- **Copy the stored metadata and re-resolve the date** — the stored record mixes what the bytes say with what the
  path says, so a second implementation would have to keep the two apart and follow every later date rule. Reading
  the header again is part of the 0.14 ms a copy now costs in all, and it cannot get a path fact wrong.
- **Skip the read when size and name match a catalogued file** — not proof. Priority one is never losing a photo;
  the full hash is the only thing that says two files are the same.
- **Take over from sampled identities** — three windows do not prove the rest of the file.
- **Take over placeholders too** (a copy of a file waiting for a decoder would wait without being decoded) — the
  decode attempt is what records why there is no preview, at this run's decoder generation; skipping it would need
  the generation rules here as well. Such files are rare and their "decode" fails fast.
- **Decide in the reader, before the buffer is handed over** — the identity is computed by the worker from the
  buffer; moving it would change the memory accounting of ADR-0010 for no further gain.

## Consequences
- A second copy of a library scans at the speed of reading and hashing it.
- One indexed catalog read and one thumbnail-store read per analysed file.
- Copies analysed at the same moment as their original are both decoded: the donor must be committed.
- A donor decoded by an older build passes its hashes on as they are; byte-identical files are grouped by identity,
  so grouping does not depend on it. The corpus gate is unchanged (medium corpus: precision, recall and keeper
  accuracy 1.0000, no must-not-merge violation, 3,369 of 8,881 analysed files taken over).
- TIFFs decoded while they are read (ADR-0086) are decoded before their identity is known and gain nothing.

## Revisit when
The read itself becomes the cost that matters (a catalogued hash per stat fingerprint across sources), or files
over 256 MB get a full identity.
