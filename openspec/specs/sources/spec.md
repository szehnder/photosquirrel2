# sources Specification

## Purpose
Lets the user register the folders and drives that hold their backups and lets PhotoSquirrel recognise a drive
it has seen before, even at a different mount point, without ever writing to it.

## Requirements

### Requirement: Add a source
The user SHALL be able to add a folder as a source. Adding SHALL record its root path and the volume identity where the operating system exposes one at once, at a cost independent of the number of files, opening no file. Its first completed scan SHALL record its total size and a content fingerprint of up to 64 sampled files from what the scan identified, reading no file for it.

#### Scenario: Add a source
- **WHEN** the user adds the `drive-a` root of the small corpus as a source and then scans it to completion
- **THEN** the source is listed with its root path at once, without a size or fingerprint, and after the scan with its total size and a fingerprint of at most 64 files, the scan having opened each file at most once

#### Scenario: Missing folder rejected
- **WHEN** the user adds a path that does not exist
- **THEN** no source is created and the error names the path

#### Scenario: Adding reads no file whatever the tree size
- **WHEN** a folder of 6 files and a folder of 3,000 files with the same subfolders are added through a counting file layer
- **THEN** neither add opens a file or stats a file entry, and both make the same number of metadata calls and folder listings

#### Scenario: Interrupted first scan records the fingerprint later
- **WHEN** a source's first scan is cancelled and then resumed to completion
- **THEN** the cancelled run records no fingerprint and the resumed run records the total size and fingerprint

### Requirement: Adding writes nothing to the source
Adding, fingerprinting, re-linking or removing a source MUST NOT create, modify or delete anything inside the source tree.

#### Scenario: Adding writes nothing to source
- **WHEN** a source is added and fingerprinted
- **THEN** a snapshot of the tree (paths, sizes, modification times) is identical before and after

### Requirement: Paths stored relative to the root
Files SHALL be recorded by source and path relative to the source root, so a new mount point does not change their identity.

#### Scenario: Paths are relative
- **WHEN** a source at `/mnt/usb1/Photos` containing `2010/a.jpg` is scanned
- **THEN** the file is recorded as `2010/a.jpg` in that source

### Requirement: Re-link a moved source
When a source's root is missing, the source SHALL be shown as offline, and the user SHALL be able to re-link it to a new root; re-linking MUST be confirmed only when the sampled content fingerprint matches. A source without a recorded fingerprint SHALL be checked by the files its scans identified so far, and one with no identified file SHALL be re-linked without a check. A completed scan with no file to sample SHALL leave the fingerprint unset, so a later completed scan records it.

#### Scenario: Remounted drive relinked
- **WHEN** a scanned corpus drive is moved to a new path and re-linked to it
- **THEN** the source keeps its history and a rescan reports 0 new and 0 changed files

#### Scenario: Wrong drive rejected
- **WHEN** a source is re-linked to a folder whose sampled files do not match its fingerprint
- **THEN** re-linking is refused with a mismatch count and the source stays offline

#### Scenario: Never scanned source relinked
- **WHEN** a source that was added but never scanned is moved and re-linked to its new path
- **THEN** it is re-linked without a fingerprint check and its first scan records the fingerprint

#### Scenario: Source empty at its first scan records the fingerprint later
- **WHEN** an empty folder is added and scanned to completion, photos are copied into it and it is scanned again, then it is moved and re-linked to another drive and to its new path
- **THEN** the first scan records a size of 0 and no fingerprint, the second records a fingerprint, the other drive is refused with a mismatch count and the new path is accepted

#### Scenario: Relink after an interrupted first scan
- **WHEN** a source whose first scan was cancelled after identifying some files is moved, then re-linked to its new path and to another drive
- **THEN** the new path is accepted and the other drive is refused with a mismatch count

### Requirement: Overlapping sources folded
A source whose root lies inside another source's root SHALL be folded into the outer source, keeping the inner source's file history under the outer source's relative paths.

#### Scenario: Inner source folded into outer
- **WHEN** `drive-a/Backup 2015` is added and scanned, then `drive-a` is added
- **THEN** one source remains and each previously scanned file exists once with its prior stage and results

#### Scenario: Inner of existing reported
- **WHEN** `drive-a` is a source and the user adds `drive-a/Backup 2015`
- **THEN** no new source is created and the user is told it is already covered by `drive-a`

### Requirement: Offline sources stay browsable
An offline source's files, metadata and thumbnails SHALL remain in the catalog and visible, marked as offline.

#### Scenario: Unplugged source is offline
- **WHEN** a scanned source's root is removed and sources are refreshed
- **THEN** the source status is offline and its files are still listed with thumbnails

### Requirement: Remove a source from the catalog
Removing a source SHALL require confirmation, SHALL remove only catalog records for that source and MUST NOT touch files on disk.

#### Scenario: Remove keeps files on disk
- **WHEN** the user removes a scanned source and confirms
- **THEN** its catalog records are gone and the source tree on disk is unchanged

### Requirement: Sources record whether file ids are stable
When a source is added, re-linked or scanned, the application SHALL record from the operating system whether its filesystem keeps file ids across mounts (not on FAT or exFAT; unknown where it cannot tell), and `sources list` SHALL show it. A quarantine move SHALL NOT compare file ids on a filesystem that does not keep them.

#### Scenario: exFAT source shows unstable file ids
- **WHEN** a source is added on a filesystem the probe reports as exFAT and `sources list --json` is run
- **THEN** the source has `stable_file_ids` false

#### Scenario: Quarantine after a remount is not refused for a new inode
- **WHEN** a file on a filesystem without stable file ids is planned for quarantine and its inode number differs from the catalog's while its size, time and content are unchanged
- **THEN** the move goes ahead

### Requirement: Volume identified on any local filesystem
On Linux, a source's volume SHALL be identified, giving its filesystem type, device, UUID and device class, also when the device number the folder reports is not the one the mount table lists, as on btrfs subvolumes and bind mounts. The mount whose mount point is the longest prefix of the folder's path SHALL then be used, and the UUID and device class SHALL come from that mount's device.

#### Scenario: Volume on a btrfs subvolume identified
- **WHEN** a folder on a btrfs subvolume whose reported device number is not in the mount table is identified
- **THEN** its filesystem type is btrfs, its device is the mounted partition, and its UUID and device class are those of that partition

#### Scenario: Longest mount point wins
- **WHEN** a folder lies under mount points `/`, `/home` and `/home/me/photos` and its device number matches none of them
- **THEN** the `/home/me/photos` mount is used, including when its mount point contains an escaped space

#### Scenario: Workspace volume identified
- **WHEN** the volume of the folder holding the test suite is identified on Linux
- **THEN** it has a filesystem type and a device class hint

### Requirement: Missing volume identity recorded at the next scan
A source with no recorded volume UUID or device hint SHALL record the ones found at its next scan, and a recorded volume UUID MUST NOT be replaced by a scan.

#### Scenario: Source added before the fix gains its identity
- **WHEN** a source recorded without a volume UUID or device hint is scanned on a volume that now identifies
- **THEN** the source records that volume's UUID and device hint, and a later scan from a different volume UUID does not change the recorded one

### Requirement: A reconnected source goes online without a restart
Refreshing the sources SHALL re-check every source's root and SHALL mark a source online when its root is a folder on the volume the source was added from, whatever its status was before. A scan SHALL be startable on it. An empty mount point of another volume SHALL stay offline.

#### Scenario: Reconnected source goes online on refresh
- **WHEN** a source's root is removed, sources are refreshed, the root comes back and sources are refreshed again
- **THEN** the source is offline after the first refresh and online after the second

#### Scenario: Empty mount point of another volume stays offline
- **WHEN** a source's recorded volume differs from the volume now at its root
- **THEN** a refresh leaves the source offline

#### Scenario: Reconnected source can be scanned
- **WHEN** a source that was offline is reachable again and a scan of it is started without a refresh
- **THEN** the run starts, the source is online and its files are scanned

### Requirement: Checking a root is bounded
Checking a source's root SHALL wait at most the configured limit (5 seconds by default) and SHALL count an unanswered check as offline. Roots SHALL be checked in parallel. A check already running for a root SHALL be joined, not repeated, and not read as the root being offline.

#### Scenario: Hung root is offline within the limit
- **WHEN** the check of one source's root stalls longer than the limit
- **THEN** a refresh returns after about the limit with that source offline and the others as they are

#### Scenario: Hung root is not checked twice
- **WHEN** a refresh is repeated while the first check of a root is still stalled
- **THEN** the root is offline at the limit and no second check of it is started

#### Scenario: Overlapping refreshes share one check
- **WHEN** two refreshes run at the same time and the root answers within the limit
- **THEN** both report the source online and the root was checked once

#### Scenario: A panicking check reads offline then recovers
- **WHEN** the check of a root panics and the next check succeeds
- **THEN** the first reads offline at once and the next reads online

#### Scenario: Slow root is waited for longer when a scan starts
- **WHEN** a root answers after the refresh limit but within the scan-start limit
- **THEN** the scan starts and scans that source

#### Scenario: Timeout during a scan keeps the stored status
- **WHEN** a refresh during a running scan gets no answer from an online source in time
- **THEN** the source stays online, while a definite "not there" answer still marks it offline

### Requirement: Volume identified on macOS and Windows
On macOS and Windows a source SHALL record the identifier, the label, the filesystem type and the device class of the volume its root is on, as on Linux, without starting another program and without opening or writing any file of the source. A volume the system gives no identifier for SHALL be recorded without one.

#### Scenario: Volume of a folder identified on macOS and Windows
- **WHEN** the volume of a folder on a local disk is looked up on macOS or Windows
- **THEN** it has an identifier, a filesystem type and a device, and looking it up again gives the same identifier

#### Scenario: Two disk images at one mount point are two volumes
- **WHEN** two disk images with different labels are mounted one after the other at the same folder
- **THEN** each reports its own identifier and its own label, and the same image mounted again reports the identifier it had

### Requirement: Another drive at a source's path is not that source
A source whose recorded volume identifier differs from the identifier of the volume now at its root SHALL be offline, on every platform, and SHALL be reported as having another drive at its path so that a re-link can be offered. It SHALL go online again when its own volume is back.

#### Scenario: Another drive at the same path is refused
- **WHEN** a source's root is a folder on a volume with another identifier than the recorded one and the sources are refreshed
- **THEN** the source is offline and reported as another drive at its path, and once the recorded volume is back a refresh reports it online without that mark

#### Scenario: Real second drive at the mount point is refused
- **WHEN** a source is added on a mounted disk image, that image is unmounted and another image with the same folders is mounted at the same place
- **THEN** a refresh reports the source offline with another drive at its path, and after the first image is mounted there again a refresh reports it online

### Requirement: Sources report the volume label and when they were last seen
A source SHALL report its volume's label, when the volume has one, and the time its root was last found online. The time SHALL be recorded when a scan starts on the source, when it is re-linked and when a refresh finds it online, and SHALL NOT advance while the source is offline. Neither SHALL need a change of the catalog's format.

#### Scenario: Label and last seen reported
- **WHEN** a source is added and scanned
- **THEN** it reports the label its volume has and a last-seen time not earlier than the start of the scan

#### Scenario: Last seen does not advance while offline
- **WHEN** a scanned source's root goes away and the sources are refreshed later
- **THEN** the source is offline and its last-seen time is the one recorded while it was online

#### Scenario: Label with separators survives storage
- **WHEN** a volume label contains a semicolon, a percent sign or an equals sign
- **THEN** the stored source reports the same label and its device class and file-id facts are unchanged

#### Scenario: Sources row shows the volume label and last seen
- **WHEN** the Sources view lists an offline source with a volume label and a last-seen time, and another whose path holds another drive
- **THEN** the first row names the label and how long ago the drive was seen, and the second says another drive is at this path and offers the re-link

### Requirement: Each source has a drive summary
Each source SHALL have a summary computed from the catalog without reading any source: its photos, each counted once per distinct content, with their bytes, split into photos in the library, photos only on this drive, and photos another source also holds, per other source, online or not. Excluded files, files not examined, unreadable files and files gone since the scan SHALL be counted apart.

#### Scenario: Photos only on a source are counted
- **WHEN** a source holds ten photos of which three are byte for byte on another drive and two have a verified library copy, beside excluded clutter
- **THEN** its summary counts ten photos, five only on this drive with their bytes, two in the library, three on the other source and none of them in the library, the clutter apart, and it is not called safe to wipe

### Requirement: The same photo is the same bytes
For the drive summary two files SHALL count as the same photo only when their full content identities are equal. A resized or re-saved version on another source SHALL NOT count as a copy and SHALL be reported only as information. A file identified by samples SHALL never count as a copy of another file.

#### Scenario: Resized version elsewhere is not a copy
- **WHEN** a photo's duplicate group has its best copy on another source and the two files differ in bytes
- **THEN** each file is only on its own source, the summary says that another version exists elsewhere and that it is not a copy, and neither source is called safe to wipe

#### Scenario: File identified by samples is never a copy
- **WHEN** two sources each hold a file with the same sampled identity
- **THEN** each summary counts it as only on this drive and says it was compared by samples

### Requirement: Folders of one drive are not elsewhere
A source on the same volume as the summarized source SHALL be listed as another folder of the same drive, and its copies SHALL NOT count as copies elsewhere. A source without a volume identity SHALL count as a drive of its own.

#### Scenario: Another folder of the same drive is not elsewhere
- **WHEN** two sources are folders of one volume and hold the same photos, and a third source without a volume identity holds one of them
- **THEN** the photos held only by the two folders are only on this drive, the other folder is listed as a folder of the same drive, and the third source counts as elsewhere

### Requirement: Safe to wipe is stated only when it holds
A source SHALL be called safe to wipe only when a scan of it has finished, none of its files is unexamined, unreadable or waiting for a rescan, and every one of its photos is in the library: its own bytes or the best copy of its duplicate group, by a ledger entry of a verified copy that is still in the library folder with its recorded size. Otherwise the summary SHALL say what stands against wiping. Excluded files SHALL NOT stand against it.

#### Scenario: Safe to wipe when every photo is in the library
- **WHEN** every photo of a scanned source has its own bytes or its group's best copy in the library and the source also holds excluded clutter
- **THEN** the summary says the source is safe to wipe, and it did not say so while one group's best copy was not yet in the library

#### Scenario: Source not fully examined is never called safe
- **WHEN** a source has never been scanned, or no scan of it has finished, or files of it were found and not examined
- **THEN** its summary says what is not known and does not call it safe to wipe, even when every examined photo is in the library

#### Scenario: Library copy that is gone does not count
- **WHEN** a library copy is removed from the library folder, or the library folder is not reachable
- **THEN** the photo it covered is no longer counted as in the library, the source is not called safe to wipe, and an unreachable library is named as the reason

### Requirement: Identical copies elsewhere are a weaker statement
When every photo of a source is in the library or byte for byte on sources on other drives, and some are not in the library, the summary SHALL make a separate statement that names those sources, says which are offline, and says the drive is safe to wipe only while those copies are kept. It SHALL NOT use the statement made for a source whose photos are all in the library.

#### Scenario: Identical copies elsewhere give the weaker statement
- **WHEN** five of a source's six photos are not in the library but are byte for byte on two other drives, one of them offline
- **THEN** the summary does not open with safe to wipe, says that five of six are not in the library, names both sources and that one is offline, and says the drive is safe to wipe only while those copies are kept

### Requirement: The Sources view shows the drive summary
The Sources view SHALL show each source's summary as one line under its row and a breakdown that opens on request, read off the interface thread when the view opens, on Refresh and when a scan ends. When a source has photos only on it, the breakdown SHALL offer a link that opens the Library on exactly those photos.

#### Scenario: Sources row shows the drive summary
- **WHEN** the Sources view shows two sources with summaries
- **THEN** each row carries its one-line statement, Details opens that source's breakdown only, the breakdown of a source with photos only on it offers the link with their count, and a source with none offers no link
