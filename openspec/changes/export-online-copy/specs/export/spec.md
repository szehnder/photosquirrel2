## MODIFIED Requirements

### Requirement: Offline sources deferred
Keepers on offline sources that cannot be read from a byte-identical copy on an online source SHALL be shown in the plan as unavailable, skipped by the export and left pending. Each unavailable file SHALL name what to connect: its source with the volume label when one is recorded, and every offline source that holds a byte-identical copy.

#### Scenario: Offline source files deferred
- **WHEN** an export is planned while one corpus drive is offline
- **THEN** that drive's keepers without a byte-identical copy on another drive are listed as unavailable and remain pending after the export, and no file is read from the offline drive

#### Scenario: Unavailable file names the drives to connect
- **WHEN** a keeper is on an offline source with a volume label, its only byte-identical copy is on a second offline source and a resized copy is on an online source
- **THEN** the plan lists the keeper as unavailable with the label of its drive and the second source as also holding it, copies nothing for the group, and the summary of drives to connect counts the file for both drives

## ADDED Requirements

### Requirement: Identical online copy read for an offline keeper
When a keeper-set file's source is offline and a member of its group with the same full content identity is on an online source, the export SHALL copy from that member with the same verified protocol, to the path, name and file time the keeper would have had. The plan SHALL name the file read and the keeper; the ledger SHALL record the file read. A member with other content or a sampled identity SHALL NOT be read in the keeper's place.

#### Scenario: Identical online copy is read
- **WHEN** a keeper named IMG_0001.JPG is on an offline source and a byte-identical copy named "Copy of IMG_0001.JPG" with another file time is on an online source
- **THEN** the plan copies one file from the online copy and names the keeper it stands for, the export writes IMG_0001.JPG in the keeper's dated folder with the keeper's file time and bytes, the ledger row names the copy read, and the offline source is never opened

#### Scenario: Lesser online copy is not read
- **WHEN** a keeper is on an offline source and only a resized copy of it is on an online source
- **THEN** the plan lists the keeper as unavailable and copies nothing for the group

#### Scenario: Sampled identity is not substituted
- **WHEN** a keeper with a sampled identity is on an offline source and a member with the same sampled identity is on an online source
- **THEN** the plan lists the keeper as unavailable and plans no copy of it

#### Scenario: Manifest names the copy read and the keeper
- **WHEN** an export reads an identical online copy in place of an offline keeper with sidecars on
- **THEN** the manifest line gives the copy's path as the source path, the keeper's path as the file it was read for and both among the source paths, and the sidecar lists both source paths

#### Scenario: Changed copy fails verification
- **WHEN** the online copy planned in place of an offline keeper has other bytes of the same size than when it was scanned
- **THEN** the export reports a hash mismatch for that file, nothing appears at its library path and the ledger records no completed copy

#### Scenario: Export again after the drive returns copies nothing
- **WHEN** an export read an identical copy for an offline keeper, the keeper's source comes back online and the export is planned again
- **THEN** the plan copies nothing, lists the keeper as already exported and names no file as read in its place

### Requirement: Sets stay whole when files are read from copies
Each file of a RAW+JPEG keeper set or of a Live Photo pair SHALL be read from its own source or from its own byte-identical online copy, independently of the other files. When any file of the set can be read from neither, the whole set SHALL stay unavailable and nothing of it SHALL be copied.

#### Scenario: Pair files read from their own copies
- **WHEN** a RAW+JPEG keeper set is on an offline source, a byte-identical copy of the RAW is on a second source and one of the JPEG on a third, both online
- **THEN** the plan copies both files under one stem, each from its own copy, and the export writes both

#### Scenario: Pair with one unreadable file stays unavailable
- **WHEN** a RAW+JPEG keeper set is on an offline source and only the JPEG has a byte-identical online copy
- **THEN** both files are listed as unavailable, the JPEG marked as readable, nothing is copied and the summary of drives to connect names only the offline source

#### Scenario: Live Photo read from identical copies
- **WHEN** a Live Photo still and its video are on an offline source and byte-identical copies of both are on an online source
- **THEN** the plan copies the still and the video together under one stem from the online copies

### Requirement: Better copies read from an identical online copy
When the user asks to upgrade and a better copy's source is offline, the export SHALL read a byte-identical online copy of it by the same rule, and SHALL leave the group covered and list the better copy as unavailable when there is none.

#### Scenario: Upgrade reads an identical copy of an offline keeper
- **WHEN** a resized copy was exported, the group's keeper is now a larger original on an offline source with a byte-identical copy on an online source, and the export is run with upgrade
- **THEN** the original's bytes are copied beside the earlier library copy from the online copy, as a better copy of it

### Requirement: The plan says which copy is read
The Export view's plan summary, the CLI dry run and its JSON output SHALL say how many files are read from an identical copy because their keeper's source is offline, and the CLI SHALL name for each such file the copy read and the keeper. Both SHALL name the drives to connect for the unavailable files.

#### Scenario: CLI dry run names the copy read
- **WHEN** two scanned sources hold the same photo, the source of its keeper goes away and `export dry-run` runs with and without `--json`
- **THEN** the JSON lists the file with the online copy's path as its source and the keeper's file and source under `instead_of`, the totals count one substituted file and no unavailable one, and the text output says the copy is read because the keeper's source is offline

#### Scenario: Plan summary counts copies read in place of offline keepers
- **WHEN** the Export view shows a plan with three files read from identical copies and two unavailable files on a labelled drive
- **THEN** the summary says three files are read from identical copies because their best copy's drive is offline, and the unavailable tile names the drive to connect by its label
