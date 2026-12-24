# Design

## Context

- The analysis step gets a file's bytes in one buffer (ADR-0010), computes the content identity from it, extracts
  the metadata, decodes, hashes and makes the thumbnail. Thumbnails are stored per content identity (ADR-0016), and
  the store never replaces stored pixels (ADR-0120), so the thumbnail of a second copy is made and then dropped.
- The catalog has an index on the content identity.
- Shot-quality scores are computed from the stored thumbnail at the end of a scan (ADR-0135).

## Goals / Non-Goals

**Goals:** no decode for bytes that are already analysed; the row written is the row a decode would have written;
grouping unchanged (corpus gate, ADR-0025).
**Non-Goals:** see the proposal's Out of scope.

## Decisions

### D1. The donor is found by full content identity, after the read (ADR-0011, ADR-0144)
Once the identity is known, the worker asks the catalog for a row with the same digest and identity kind **full**.
A sampled identity never asks and never answers: three windows of a file over 256 MB do not prove the rest.

### D2. What makes a row a donor (ADR-0144)
All of: stage `thumbed`; no `decoder_missing` (ADR-0091); no `decode_failure` (ADR-0098); no placeholder stamp
(ADR-0109), so the question of decoder generations does not arise (a generation only ever re-queues placeholders);
its `colour` equals the asking file's own colour space as its own probe read it (ADR-0113: not NULL, not
`unchecked`, not `unconverted:`); for a still, perceptual hashes of the current version (ADR-0012); for a video, no
hashes. And the thumbnail store holds pixels for the content, of the file's kind (image or poster frame). Rows that
are stale in their *metadata* (ADR-0105, ADR-0117) or their date rules (ADR-0071) can still be donors, because
neither is taken from them (D3).

### D3. Only the decode's products are taken; the header is read again (ADR-0010, ADR-0069)
Taken: the perceptual hashes; the preview (nothing is written to the store). Not taken: the metadata. It is
extracted from the file's own bytes, which are in memory anyway, with its own path and file time, by the code that
does it for every file. This keeps folder dates and file-time dates per file without a second implementation that
would have to separate content facts from path facts in a stored record, and it makes the metadata and date
versions of the donor irrelevant. The class and its facts come from the file's own probe, as before.

### D4. Shot quality is per content (ADR-0135)
The end-of-scan pass asks, per unscored file, whether a file of the same content has a score of the current
version (or was tried and has none) and copies it; within a page it remembers what it computed.

### D5. A switch for measurements
An engine option (on by default) turns the reuse off. The `scan-analysis-12mp` budget, whose 2,000 paths are 50
contents, sets it off: it measures the decode.

### D6. Budget (ADR-0026, ADR-0144)
`rescan-identical-backup`: wall time per file of scanning a source of 2,000 paths that are byte copies of 50
already scanned 12 MP JPEGs, regroup and shot-quality pass included.

## Risks / Trade-offs

- A donor row decoded by an older build keeps its hashes; a copy decoded today by a changed decoder could hash
  differently. The two are byte-identical and are grouped by identity, not by hash, so the group is the same; and
  the copy ends in the state every rescan leaves the donor in.
- One catalog read and one store read per analysed file (index lookups).
- Two copies analysed in the same instant are both decoded, as before: the first is not committed yet.

## Verification

```
cargo test -p ps-scan --test reuse -- --test-threads=4
cargo test -p ps-scan --test previews -- copy_of_a_video --test-threads=4
cargo test -p ps-scan -p ps-catalog -- --test-threads=4
cargo xtask bench --check --only rescan-identical-backup --only scan-analysis-12mp
photosquirrel-cli eval-corpus <medium corpus>
openspec validate identical-copy-reuse --strict && cargo xtask spec-coverage
```
