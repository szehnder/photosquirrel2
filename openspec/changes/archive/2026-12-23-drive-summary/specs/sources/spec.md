## ADDED Requirements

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
