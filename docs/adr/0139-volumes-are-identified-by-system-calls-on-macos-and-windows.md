# 0139. Volumes are identified by system calls on macOS and Windows; the Windows identity is the volume serial number

- Status: accepted
- Date: 2026-12-23
- Deciders: maintainers

## Context
A source records its volume's UUID so that another drive mounted at the same path is not taken for it (ADR-0006,
ADR-0136). Only Linux looked a volume up; on macOS and Windows a source had no UUID, no label and an unknown device
class, so two drives that mount at `/Volumes/Untitled` or `E:` were one source and a rescan marked one drive's files
missing and filed the other's under its id. The lookup runs inside every root check (bounded to 5 s, ADR-0136), at
every add (constant cost, ADR-0121) and at every scan start, so it must be cheap and must never open a file of the
source (ADR-0004).

## Decision
- **macOS.** `statfs` gives the filesystem type, the mounted device and whether the mount is local (not local is a
  network source). `getattrlist` with `ATTR_VOL_UUID` and `ATTR_VOL_NAME` gives the volume UUID and label; a missing
  or all-zero UUID means the volume has none. The device class of a local volume is the `Medium Type` of the
  `Device Characteristics` found from the BSD device towards its parents in the I/O registry; not found is unknown.
- **Windows.** `GetVolumePathNameW`, `GetVolumeInformationW`, `GetDriveTypeW` and
  `GetVolumeNameForVolumeMountPointW`. The recorded UUID is the volume serial number written `XXXX-XXXX`. The volume
  GUID path is recorded as the device only. The device class is the storage seek-penalty property; a network drive is
  network.
- **No helper program** (`diskutil`, `wmic`, PowerShell) is started.
- The FFI is hand-declared in one module per system under `#[allow(unsafe_code)]`, using `libc` and `windows-sys`,
  which the workspace already has. No new crate.
- The root check uses a UUID-only lookup; the full identity (with the I/O registry or the storage query) is read at
  add, re-link and scan start.
- The volume label and the time a source was last found online are kept in the existing device hint (`label=`,
  `seen=`), so the catalog's format does not change.
- The rule of ADR-0136 is unchanged: both UUIDs known and different is another volume; an unknown side accepts. The
  check now also says which of "not there" and "another volume" it found.

## Alternatives considered
- **`diskutil info -plist`** — everything in one call, but a process of 50-100 ms inside every root check and at every
  window focus with an offline source, and a second thing to bound with a timeout.
- **DiskArbitration** — gives UUID and name but not the medium type, and needs a session and a run loop for nothing
  `getattrlist` does not already give.
- **Crates (`core-foundation`, `io-kit-sys`, `sysinfo`)** — a dozen functions do not justify a dependency of an I/O
  crate; `sysinfo` lists disks but not the volume UUID.
- **The Windows volume GUID as identity** — it is the mount manager's name for a device on one machine: a card reader
  slot keeps it whatever card is in, and a catalog opened on another PC would read every source as another drive.
- **GUID and serial together** — inherits the GUID's machine dependence.

## Consequences
A second drive at a source's path reads offline on all three systems and nothing of it is scanned. Sources added
before this decision gain their identity at their next scan and can be confused once more until then. A reformatted
volume is another volume: re-link checks the fingerprint and records the new UUID. Two sector-by-sector clones are
the same volume to this check. Windows serial numbers are 32 bits: two different drives of one owner colliding *and*
mounting at the same path is accepted as negligible. The Windows code is verified only on the Windows runner.

## Revisit when
A catalog migration is next written (move the label and the last-seen time to columns), or a filesystem turns up whose
UUID is not stable across mounts on macOS.
