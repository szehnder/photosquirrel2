# 0147. I/O lanes are per volume: sources on one volume share a lane

- Status: accepted
- Date: 2026-12-23
- Deciders: maintainers

## Context
ADR-0009 is titled "per-volume I/O lanes", but its decision says "each source gets an I/O lane", and that is what
was built: one dispatcher and one adaptive pool of 1 to 16 readers per source. Two folders added from the same hard
disk therefore got two lanes whose readers seek against each other, each lane measuring a device the other one is
disturbing; the controller of either cannot find the two readers a spinning disk wants. When ADR-0009 was written
only Linux identified a volume. Since ADR-0139 every platform records a volume UUID.

## Decision
- A run groups its sources with work into lanes **by volume identity**: the volume UUID found when the scan starts,
  else the recorded one. Sources with the same identity share one lane; a source without an identity (network
  shares, filesystems that give none) keeps a lane of its own, as before.
- A shared lane reads its sources **one after the other**, in the run's source order, each in directory order. One
  dispatcher, one pool of readers, one controller: the limits of ADR-0009 (1 to 16 readers, two buffers per reader)
  now hold per volume.
- The lane starts with the most cautious reader count among its sources' device classes (they are one device; a
  class recorded differently for one of them does not raise the start).
- A source whose root goes away stops only its own files: the lane goes on with the volume's other sources.
- Progress reports the lane's readers on the source being read; the lane's other sources report none.
- The walk (directory listing, no file contents) stays one thread per source.

## Alternatives considered
- **Key by physical disk** (the device behind the partition) — two partitions of one hard disk also seek against
  each other. The device name is recorded only as a hint for people (ADR-0139), is not comparable across systems
  (`/dev/disk4s1`, a Windows volume GUID path) and APFS containers and RAID sets make "the disk" ambiguous. The
  volume is the identity every platform gives.
- **Interleave the sources of a lane** (round robin) — both make progress at once, but a spinning disk then
  alternates between two directory trees; reading in directory order (ADR-0009) is the point of a lane.
- **Share only on rotational devices** — an SSD does not mind, but the lane controller already finds the
  concurrency a device gives, and one rule is simpler than two.
- **One lane per source with a shared reader limit per volume** — two dispatchers competing for one pool keep the
  interleaving and add a second mechanism.

## Consequences
Two folders of one hard disk are read by at most that disk's lane (start 2, at most 16 readers) instead of twice
that. Sources of one volume finish one after the other rather than side by side; the second one's row shows no
readers until the first is done. On an SSD the lane's 16 readers serve several folders that had 16 each; analysis is
CPU-bound, so throughput is expected to hold (the scan budgets are the check). Two partitions of one disk, and two
folders of one network share, still get a lane each. Concurrent walks of one disk's folders still compete.

## Revisit when
A physical-disk identity that is comparable across platforms is recorded, or walks of folders on one spinning disk
are measured to cost more than their serialization would.
