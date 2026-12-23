# Design

## Context

- `ps_scan::source::volume_info` is the one place a volume is identified. Linux reads the mount table and
  `/dev/disk/by-uuid` (ADR-0006, `btrfs-volume-identity`); every other system returned an empty answer.
- The root check (`root_is_online`, ADR-0136) compares the recorded UUID with the one found now and accepts when
  either is missing. With no UUID on macOS and Windows it accepted every folder.
- A scan start runs the same check per source; an offline source is not walked, so nothing is diffed or marked
  missing for it. The gap was only that the check could not see the swap.
- The `source` table has `volume_uuid` and a free-form `device_hint` (`class=..;fs=..;dev=..;ids=..`). Another
  branch owns catalog migrations 0028 and up.

## Goals / Non-Goals

**Goals:** the same identity on macOS and Windows as on Linux; another drive at a source's path is never scanned as
that source; no schema change; the lookup stays cheap enough for the bounded root check (ADR-0136).
**Non-Goals:** see the proposal's Out of scope.

## Decisions

### D1. macOS: `statfs` + `getattrlist` for identity, the I/O registry for the device class (ADR-0139)
- `statfs` gives the filesystem type, the mounted device (`/dev/disk4s1`, `//user@nas/share`) and whether the mount
  is local. Not local is `network`.
- `getattrlist` with `ATTR_VOL_UUID | ATTR_VOL_NAME` gives the volume UUID and label in one call. macOS derives a
  stable UUID for FAT and exFAT volumes too (checked on disk images of HFS+, APFS, exFAT and FAT16). A filesystem
  that answers with no UUID or an all-zero one has none (network shares): the fingerprint identifies it, as before.
- The device class of a local volume: the I/O registry entry of the BSD device, searched towards its parents for
  `Device Characteristics` / `Medium Type` (`Solid State`, `Rotational`). Not found (disk images, some USB
  bridges) is `unknown`; the lane controller corrects it (ADR-0009).
- No `diskutil`: a process per check costs 50-100 ms and would run inside every root check.
- The FFI is hand-declared (libc's `getattrlist`, a dozen CoreFoundation and IOKit functions) in one module under
  `#[allow(unsafe_code)]`, as `ps-service`'s power module does. `libc` is already a workspace dependency.

### D2. Windows: the volume serial number is the UUID (ADR-0139)
- `GetVolumePathNameW` finds the mount point of the folder, `GetVolumeInformationW` its label, serial number and
  filesystem, `GetDriveTypeW` whether it is a network drive, `GetVolumeNameForVolumeMountPointW` the volume GUID
  path (recorded as the device, for people; not part of the identity).
- The recorded UUID is the serial number as `XXXX-XXXX`, the form Linux uses for FAT. The volume GUID is not used
  as identity: it belongs to the machine's mount manager (a card reader slot keeps its GUID whatever card is in it,
  and a catalog moved to another PC would read every source as another drive).
- Device class: `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceSeekPenaltyProperty`) on the volume opened with no
  access rights; a failure is `unknown`.
- This code cannot be run on the development machine; it is kept small and every failure degrades to "not known".

### D3. The root check says why a root is not the source
`root_is_online` answers one of: online, not there, another volume. The joined, bounded check of ADR-0136 carries
that answer. `SourceInfo` gains `other_volume` (set by a refresh, never stored): the Sources row and
`sources list` say "another drive is at this path" and point at re-link. The rule itself is unchanged: both UUIDs
known and different means another volume; an unknown side accepts.

The check uses a UUID-only lookup (`source::volume_uuid`), not the full identity: no I/O registry walk per check.

### D4. Label and last seen without a migration
- The label is a part of the device hint: `label=<text>`, with `%`, `;` and control characters percent-encoded.
- Last seen is a part of the device hint too: `seen=<unix ms>`. It is written by the catalog writer
  (`SetSourceSeen`, which edits the stored hint inside its transaction, so it cannot lose a concurrent `ids=` or
  identity update) when a scan starts on an online source, when a re-link succeeds, and when a refresh by the
  catalog's owner finds the source online and the stored time is older than a minute. An observer (the CLI's
  read-only commands) stores nothing (ADR-0136).
- A hint that is not one of ours (the synthetic library's) is left alone.
- Follow-up (tasks): dedicated columns once the branch that owns the next migrations has landed.

### D5. Sources added before this version
The existing rule (`SetVolumeIdentity`: fill a missing UUID, replace a hint that identifies nothing, never replace a
recorded UUID) now finds something to record on macOS and Windows. Until that first scan a source has no UUID and
the check accepts whatever is at the path, as it did. Not solved here: the fingerprint could tell, but checking it
means reading up to 64 files at every scan start of such a source, and a mismatch would lock out a drive whose
sampled files were deleted. Follow-up in tasks.

### D6. Linux
`VolumeIo` gains `label(rdev)` with a default of none; the real one reads `/dev/disk/by-label` (udev's `\\xNN`
escapes decoded). Nothing else changes.

## Risks / Trade-offs

- A volume whose UUID changes (reformatting; a FAT volume given a new serial) reads as another drive: re-link, which
  checks the fingerprint, fixes it. That is the intended meaning.
- Two drives cloned sector by sector share UUID and serial: they are the same source to this check, as on Linux.
- The Windows code is unverified locally (compile check only); the Windows runner's tests are its first run.

## Verification

```
cargo test -p ps-scan --lib source
cargo test -p ps-scan --test sources --test volumes
cargo test -p ps-catalog --test scanning_commands
cargo test -p photosquirrel-cli --test cli sources
cargo test -p ui-workspace --test scan_dashboard sources
cargo check -p ps-scan --tests --target x86_64-pc-windows-msvc
cargo check -p ps-scan --tests --target x86_64-unknown-linux-gnu
cargo xtask ci
openspec validate volume-identity-macos-windows --strict
```
