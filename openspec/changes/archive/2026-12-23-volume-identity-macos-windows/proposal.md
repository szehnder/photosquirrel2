# Proposal

## Why

On Linux a source records the UUID, type and device class of the volume it lives on (ADR-0006), and a root check
refuses a folder that is on another volume (ADR-0136). On macOS and Windows the volume lookup returned nothing, so a
source there has no volume UUID, no label and an unknown device class, and the root check accepts any folder at the
path. Two USB drives that both mount at `/Volumes/Untitled` (or both get `E:`) are taken for one source: a rescan
with the second drive plugged in marks the first drive's files missing and files the second drive's photos under
the first drive's id. Marking missing takes those photos out of grouping and can move keepers.

## What Changes

- **macOS**: a folder's volume is identified by system calls (the volume UUID and name, the filesystem type, the
  mounted device, local or network) and the device class from the I/O registry (solid state, rotational, unknown).
  No helper program is started.
- **Windows**: the volume is identified by its mount point, serial number, label and filesystem; a network drive is
  network; the device class of a local drive comes from the storage seek-penalty query.
- **Another drive at the path is refused**: the existing rule (a recorded UUID must match the one found now) now
  works on macOS and Windows. The source reads offline, the list says that another drive is at its path and offers
  the re-link, and a scan started then scans nothing of it and marks no row missing.
- **Sources added before this version** record their identity at their next scan (the existing rule of
  `btrfs-volume-identity`); a recorded UUID is never replaced.
- **Label and last seen**: a source reports its volume's label and when its root was last found online. The Sources
  row and `sources list` show both. They are kept in the existing free-form device hint, so the catalog schema does
  not change.
- Linux: the volume label is read from `/dev/disk/by-label`; nothing else changes there.
- ADR-0139 records how each platform identifies a volume and why no helper program is used.

## Out of scope

- A catalog migration (dedicated columns for the label and the last-seen time): a follow-up, see tasks.
- Mount or device notifications, and anything that scans by itself (ADR-0136 stands).
- Telling a pre-upgrade source without a recorded UUID from another drive at its path before its first scan after
  the upgrade: nothing recorded can tell them apart cheaply. Written down as a follow-up.
- Lanes shared per physical volume (row 58 of the roadmap).

## Impact

Capabilities: `sources`, `incremental-rescan`. Crates: `ps-scan` (volume lookup, root check, source report),
`ps-catalog` (one writer command, no schema change), `ui-workspace` (Sources row), `photosquirrel-cli`
(`sources list`). Depends on ADR-0004 (read-only sources), ADR-0006 (source identity), ADR-0007 (rescan diff),
ADR-0112 and ADR-0116 (what a filesystem keeps), ADR-0121 (constant-cost add), ADR-0136 (bounded root checks); adds
ADR-0139. No file under a source is opened or written by the lookup. The corpus gate and `rescan-nochange-100k` are
unaffected (the lookup runs once per source per check, never per file).
