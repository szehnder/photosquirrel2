# Proposal

## Why

The scan engine starts one I/O lane (a dispatcher and an adaptive pool of 1 to 16 readers) per source. Two folders
added from the same hard disk get two lanes: twice the readers the disk can serve, seeking against each other, and
two controllers each measuring a device the other one disturbs. ADR-0009 meant lanes per volume; when it was built
only Linux identified volumes. Every platform records a volume identity now (ADR-0139).

## What Changes

- Sources with the same volume identity share one lane: one pool of readers, one controller. The lane reads its
  sources one after the other, each in directory order.
- A source without a volume identity keeps a lane of its own.
- A source that goes away mid-scan stops only its own files; the lane goes on with the volume's other sources.
- The lane's reader count is reported on the source being read.

## Out of scope

- A physical-disk identity (two partitions of one disk still get a lane each).
- Two folders of one network share (no volume identity).
- The walk: directory listings stay one thread per source.
- The lane controller's rules and limits, the memory cap, the poster-frame lane.
- Any catalog format change.

## Impact

Capability: `scanning`. Crate: `ps-scan` (run sources, pipeline, options). Depends on ADR-0009 (lanes), ADR-0008
(resume, incomplete sources), ADR-0019 (sampled progress), ADR-0026 (budgets: `scan-analysis-12mp`,
`rescan-nochange-100k`, `control-latency-p95`), ADR-0139 (volume identity). New: ADR-0147, which amends ADR-0009's
"each source gets an I/O lane".
