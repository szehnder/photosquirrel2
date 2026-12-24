# Design

## Context

- `run_pipeline` spawned one `run_lane` per source with work. A lane owns a bounded queue, its readers and a
  `LaneController`; readers hand buffers to the shared CPU pool.
- A run's sources are built at scan start, where the volume of every online root is looked up anyway (ADR-0139) and
  the recorded UUID is at hand.
- Readers and the dispatcher checked `lost` of their one source and stopped when it was set.

## Goals / Non-Goals

**Goals:** one lane per volume; nothing changes for runs whose sources are on different volumes or have no
identity; no budget regresses.
**Non-Goals:** see the proposal's Out of scope.

## Decisions

### D1. The lane key is the volume UUID (ADR-0147)
A run source carries `volume`: the UUID found at scan start, else the recorded one, else none. `lane_groups` (a pure
function) groups the indices of the sources with work: equal identities share a lane, none is a lane of its own,
lanes in the order of their first source. A test hook (`ScanOptions::lane_volume`) overrides the identity per root,
as `device_class` does for the class: the test corpora are folders of one volume, and the lane tests need both
arrangements.

### D2. One dispatcher per lane, sources in order (ADR-0147, ADR-0009)
The lane's queue carries (source, file). The dispatcher walks its sources in order and each source's files in
directory order. The readers are unchanged except that the source comes with the file.

### D3. A lost source stops only its own files (ADR-0008)
The dispatcher skips the rest of a lost source and goes on; a reader drops a queued file of a lost source instead of
ending. Cancel and pause still stop the whole lane at once (`control-latency-p95`).

### D4. Start and progress
The start is the smallest `initial_readers` among the lane's device classes. The reader count is reported on the source
being read: it moves when a reader takes the first file of the lane's next source (the dispatcher is up to a queue
ahead of the readers, so it is not the one to say); a reader clears its "current folder" of the source it leaves.
No progress structure changes (ADR-0019).

## Risks / Trade-offs

- Folders on one SSD shared 2 x 16 readers and now share 16. Analysis is CPU-bound; `scan-analysis-12mp` and the
  corpus scan are the check.
- The second source of a volume shows no readers until the first is done; its row still shows its queued files.

## Verification

```
cargo test -p ps-scan --test lanes -- --test-threads=4
cargo test -p ps-scan -- --test-threads=4
cargo xtask bench --check --only rescan-nochange-100k --only scan-analysis-12mp
cargo xtask timing --runs 20
openspec validate lanes-per-volume --strict && cargo xtask spec-coverage
```
