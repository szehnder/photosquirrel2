# export Specification

## Purpose
Copies the best copy of every photo into a separate, dated library folder that photo applications can import,
verifying every byte, never touching the sources and never overwriting anything.

## Requirements

### Requirement: Plan before copying
An export SHALL first produce a plan listing each keeper not yet exported to the chosen library with its target path, plus totals of files and bytes, collisions and free space; nothing SHALL be written to the library until the user confirms the plan.

#### Scenario: Dry run writes nothing
- **WHEN** an export plan is made for the scanned small corpus into an empty library folder
- **THEN** the plan lists every expected keeper with a target path and the library folder is still empty

#### Scenario: Insufficient space blocks export
- **WHEN** the plan's total bytes exceed the library volume's free space
- **THEN** the plan reports the shortfall and the export cannot be started

### Requirement: Dated library layout
Files SHALL be placed at `<library>/<YYYY>/<YYYY-MM-DD>/<original file name>` using the capture date (a keeper named like a copy, such as `Copy of IMG_5437.JPG`, takes the cleaner name another copy in its group has); files whose filing date has month precision SHALL be placed at `<library>/<YYYY>/<YYYY-MM>/`; files whose date comes only from the file modification time SHALL be placed under `<library>/Undated/<YYYY>/<YYYY-MM-DD>/` using the local day of that time.

#### Scenario: Dated file placed by capture date
- **WHEN** a keeper named `IMG_0042.JPG` captured on 2011-08-14 is exported
- **THEN** it is copied to `<library>/2011/2011-08-14/IMG_0042.JPG`

#### Scenario: Copy-named keeper gets the clean name
- **WHEN** the keeper of a group is named `Copy of IMG_5437.JPG` and another copy in the group is named `IMG_5437.JPG`
- **THEN** it is copied to `<library>/<YYYY>/<YYYY-MM-DD>/IMG_5437.JPG`

#### Scenario: Undated file placed in Undated
- **WHEN** a keeper without any capture date and modified on 2009-02-03 is exported
- **THEN** it is copied to `<library>/Undated/2009/2009-02-03/`

#### Scenario: Undated day is the local day
- **WHEN** a keeper without any capture date, modified at 2019-07-05 03:30 UTC, is scanned and exported with the local zone America/Los_Angeles
- **THEN** it is copied to `<library>/Undated/2019/2019-07-04/`

#### Scenario: Month-precision file placed in a month folder
- **WHEN** a keeper without embedded dates whose only date is the folder `2019-07 Italy` is exported
- **THEN** it is copied to `<library>/2019/2019-07/` and its plan entry and manifest record give the date source as the folder name with precision month

### Requirement: Filing date from the duplicate group
A keeper SHALL be filed by the best capture date its duplicate group knows: its own DateTimeOriginal, CreateDate or container date, then another copy's embedded date, then a date in a copy's file name or XMP sidecar, then a date in the name of a folder holding any copy, and the file modification time (under `Undated/`) only when none exists. The plan, CLI dry run and manifest SHALL say where each date came from.

#### Scenario: Stripped keeper filed by group capture date
- **WHEN** the keeper of a duplicate group has no EXIF and was modified in 2024, and another copy in the group has DateTimeOriginal 2023-06-26
- **THEN** the keeper is placed in `<library>/2023/2023-06-26/` and its plan entry and manifest record say the date is the DateTimeOriginal of another copy

#### Scenario: Embedded date of a copy beats the keeper's folder date
- **WHEN** a stripped keeper is in folder `2019-07-04` and another copy in its group has DateTimeOriginal 2019-07-03 21:00
- **THEN** the keeper is placed in `<library>/2019/2019-07-03/` from the other copy's DateTimeOriginal

#### Scenario: Folder date of a copy files a stripped keeper
- **WHEN** a stripped keeper `IMG_0001.JPG` in folder `Downloads` has no sidecar, and another copy in its group is in folder `2019_07_04 Beach`
- **THEN** the keeper is placed in `<library>/2019/2019-07-04/` and the plan says the date is the folder name of another copy

### Requirement: Never overwrite
An export MUST NOT overwrite or modify any existing file in the library; a different file at the target name SHALL get a ` (2)`, ` (3)`... suffix, and an identical file (same full hash) already there SHALL be recorded as exported without copying.

#### Scenario: Name collision gets suffix
- **WHEN** two different keepers named `IMG_0001.JPG` from the same day are exported
- **THEN** they are copied as `IMG_0001.JPG` and `IMG_0001 (2).JPG`

#### Scenario: Existing file never overwritten
- **WHEN** an unrelated file already exists at a keeper's target path
- **THEN** the existing file's bytes and modification time are unchanged and the keeper is copied with a suffix

#### Scenario: Identical existing file adopted
- **WHEN** the library already contains a byte-identical copy of a keeper at its target path
- **THEN** no copy is made and the keeper is recorded as exported to that path

### Requirement: Verified atomic copy
Each file SHALL be written to a temporary `.ps-partial` name while its full hash is computed, flushed to stable storage, compared with the catalog identity, given the source's modification time and only then renamed into place; on mismatch the partial file SHALL be removed, the file reported and the export continue.

#### Scenario: Verified copy renamed
- **WHEN** a keeper is exported
- **THEN** the final file's full hash equals the source's, its modification time equals the source's and no `.ps-partial` file remains

#### Scenario: Hash mismatch aborts file
- **WHEN** a source file is altered after scanning and then exported
- **THEN** no file appears at its target path, the mismatch is reported and the other files are exported

#### Scenario: Large video verified fully
- **WHEN** a 300 MB video with a sampled identity is exported
- **THEN** its sampled identity is re-checked, its full hash is computed during the copy and stored in the ledger, and the written file's full hash matches it

### Requirement: Sources untouched
An export MUST open source files read-only and MUST NOT change any source file's bytes, name or modification time.

#### Scenario: Export leaves sources untouched
- **WHEN** the small corpus is exported
- **THEN** a snapshot of every source tree (paths, sizes, modification times, hashes) is identical before and after

### Requirement: Library outside sources
The library folder MUST NOT be inside any source and no source may be inside the library, whether the library or the source is chosen first.

#### Scenario: Library inside source refused
- **WHEN** the user picks a folder inside a registered source as the library
- **THEN** the export is refused with a message naming the source

#### Scenario: Library refused as a source
- **WHEN** the user adds a registered export library, a folder inside it or a folder containing it as a source
- **THEN** the source is refused with a message naming the library

### Requirement: Paired files kept together
RAW+JPEG keeper sets and Live Photo still/video pairs SHALL be exported into the same folder with matching file stems, applying any collision suffix to both.

#### Scenario: RAW JPEG pair keeps stem
- **WHEN** a keeper set `DSC_0100.DNG` and `DSC_0100.JPG` is exported where `DSC_0100.JPG` already exists from another photo
- **THEN** the pair is written as `DSC_0100 (2).DNG` and `DSC_0100 (2).JPG`

#### Scenario: Live Photo pair kept together
- **WHEN** an Apple Photos export includes `IMG_2000.HEIC` and its paired `IMG_2000.MOV`
- **THEN** both are written to the same folder with the same stem

### Requirement: XMP sidecars
When enabled, each exported file SHALL get a `<name>.xmp` sidecar containing the effective AI and user keywords as subjects, the description, people and pet counts as keywords and PhotoSquirrel provenance (content hash, source paths); sidecars SHALL be valid XMP.

#### Scenario: Sidecar contains AI keywords
- **WHEN** a keeper with insight category "pets", 1 dog and a user tag "Rex" is exported with sidecars on
- **THEN** its sidecar is valid XMP whose subjects include "pets", "dog" and "Rex" and whose provenance names its content hash

### Requirement: Sidecars in the ledger
Sidecars SHALL be recorded in the export ledger like copies: an interrupted sidecar write SHALL be cleaned up and written again, an exported file without its sidecar SHALL get one when sidecars are on, and a sidecar the export wrote SHALL keep its name when its file is copied again.

#### Scenario: Interrupted sidecar is finished on resume
- **WHEN** an export is killed while writing a sidecar and run again
- **THEN** the stale sidecar partial file is removed, every exported file has its sidecar and the export reports nothing left to do

#### Scenario: Deleted copy restored to its name
- **WHEN** a library copy whose sidecar the export wrote is deleted and the export runs again
- **THEN** the photo is copied to its original name, without a suffix, and the sidecar is left unchanged

### Requirement: Manifest
Each export SHALL append one JSON line per exported file to `<library>/.photosquirrel/manifest.jsonl` with its library path, full hash, all duplicate source paths, keeper reasons, profile and time.

#### Scenario: Manifest record per file
- **WHEN** 10 keepers are exported
- **THEN** the manifest gains exactly 10 lines, each parseable and listing every copy's source path

### Requirement: Idempotent and resumable
The export ledger SHALL record each completed copy with its size and modification time; re-running an export to the same library SHALL copy only keepers not yet exported, and an interrupted export SHALL resume, removing stale partial files of its own.

#### Scenario: Re-export copies only new
- **WHEN** the small corpus is exported, a new drive is scanned and the export is run again
- **THEN** only keepers from the new drive that were not already exported are copied

#### Scenario: Interrupted export resumes
- **WHEN** an export is killed mid-copy and run again
- **THEN** the stale `.ps-partial` file is removed, every keeper ends up exported exactly once and no file is duplicated

#### Scenario: Disk full stops cleanly
- **WHEN** the library volume runs out of space during a copy
- **THEN** the partial file is removed, the export stops with a disk-full message and completed files remain recorded

### Requirement: Re-plans trust the ledger
Planning SHALL trust a ledger-recorded copy that still has its recorded size and modification time without reading it, re-hashing only copies whose time changed, or every copy when the user asks to verify. A ledger-recorded copy still at its path whose bytes another application changed SHALL be reported as changed in the library and SHALL NOT be copied again unless the user asks.

#### Scenario: Library copy changed by another app is not copied again
- **WHEN** another application rewrites an exported library copy, changing its size, and the export runs again
- **THEN** the plan lists that copy as changed in the library, nothing is copied and no suffixed duplicate appears; only when the user asks to copy it again is a fresh copy made beside it

#### Scenario: Re-plan reads no file contents
- **WHEN** every keeper has been exported and the export is planned again
- **THEN** the plan lists them all as already exported without reading any library file, and with verify it re-hashes each of them

### Requirement: Profiles
Export SHALL offer profiles: Apple Photos (sidecars on, Live Photo pairs together), Google Photos (sidecars off) and Lightroom (sidecars on, RAW+JPEG kept), whose defaults the user can adjust per export.

#### Scenario: Sidecars adjusted per export
- **WHEN** the Export view opens with the Google Photos profile from the settings and the user turns sidecars on for this export
- **THEN** the export runs with sidecars, into the library from the settings, and the settings' defaults are unchanged

#### Scenario: Google profile omits sidecars
- **WHEN** the small corpus is exported with the Google Photos profile
- **THEN** no `.xmp` file is written

#### Scenario: Lightroom profile keeps RAW pairs
- **WHEN** the small corpus is exported with the Lightroom profile
- **THEN** every RAW+JPEG keeper set is exported as both files with sidecars

### Requirement: Offline sources deferred
Keepers on offline sources that cannot be read from a byte-identical copy on an online source SHALL be shown in the plan as unavailable, skipped by the export and left pending. Each unavailable file SHALL name what to connect: its source with the volume label when one is recorded, and every offline source that holds a byte-identical copy.

#### Scenario: Offline source files deferred
- **WHEN** an export is planned while one corpus drive is offline
- **THEN** that drive's keepers without a byte-identical copy on another drive are listed as unavailable and remain pending after the export, and no file is read from the offline drive

#### Scenario: Unavailable file names the drives to connect
- **WHEN** a keeper is on an offline source with a volume label, its only byte-identical copy is on a second offline source and a resized copy is on an online source
- **THEN** the plan lists the keeper as unavailable with the label of its drive and the second source as also holding it, copies nothing for the group, and the summary of drives to connect counts the file for both drives

### Requirement: Export from the CLI
The CLI SHALL make plans with `export --dry-run` and run exports with a library, a profile and `--yes`, with `--json` output.

#### Scenario: CLI run needs yes
- **WHEN** the CLI export run is invoked without `--yes`
- **THEN** it shows the plan, writes nothing to the library and exits with an error that names `--yes`

#### Scenario: CLI dry run prints plan
- **WHEN** the CLI export dry run runs with `--json` for the scanned small corpus
- **THEN** it prints the plan's files, target paths and totals and writes nothing to the library

### Requirement: Libraries from other catalogs are never sources
A folder holding `.photosquirrel/manifest.jsonl` is an export library whichever catalog wrote it. Adding or
re-linking a source MUST be refused when the root is such a library, is inside one, or contains one within the
first four levels below it, with a message naming the library; the scan MUST NOT walk into such a library at any
depth.

#### Scenario: Library from another catalog refused as a source
- **WHEN** the user adds, or re-links a source to, a folder that is an unregistered export library (it holds `.photosquirrel/manifest.jsonl`), a folder inside it or a folder containing it
- **THEN** the source is refused with a message naming the library, and a library nested deeper below an added source is not scanned

### Requirement: Existing libraries keep their layout
A change to the date rules MUST NOT move, rename or copy again a file the export ledger records as exported; such files SHALL stay exported at their recorded paths, only keepers not yet exported SHALL use the current rules, and the plan SHALL report how many exported copies are filed in a folder other than the one the current rules choose.

#### Scenario: Re-export after date rules change copies nothing
- **WHEN** a library is exported, the catalog is re-dated so that 20 exported undated keepers get folder dates, and the export is planned and run again
- **THEN** nothing is copied, no file in the library is moved or added, and the plan reports 20 copies filed under earlier date rules

#### Scenario: New keeper uses the current rules beside old copies
- **WHEN** after that re-dating a new EXIF-less keeper in folder `2019-07-04` is scanned and exported
- **THEN** only it is copied, to `<library>/2019/2019-07-04/`

### Requirement: Library of another catalog flagged
When the chosen library holds `.photosquirrel/manifest.jsonl` but this catalog has no ledger rows for it, the plan SHALL warn that the library was written by another catalog and that files already in it may be copied again into different folders; the export SHALL still never overwrite a file.

#### Scenario: Unknown library warned in the plan
- **WHEN** a library exported by one catalog is chosen as the target by a second catalog of the same sources and the export is planned with `--json`
- **THEN** the plan carries the other-catalog warning and the library's existing files are unchanged after the run

### Requirement: Groups already in the library are not copied again
When no file of a duplicate group's keeper set has a library copy but another member of the group has one recorded in the export ledger and still at its path, the group SHALL count as already exported and the export SHALL copy nothing for it unless the user asks, whatever changed the keeper. The earlier copy SHALL never be removed, replaced or renamed. A keeper set with some of its files in the library SHALL still be completed beside them.

#### Scenario: Better keeper after export copies nothing
- **WHEN** a JPEG is exported, its HEIC original is then scanned with a HEIC decoder and becomes the keeper of the JPEG's group, and the export runs again
- **THEN** no file is copied, every file in the library is byte-identical and at its path, and the plan lists 1 better copy naming the group, the JPEG's library path and the HEIC

#### Scenario: Manual keeper change after export copies nothing
- **WHEN** the user makes another member the keeper of an exported group and the export runs again
- **THEN** nothing is copied and the plan lists that group's better copy

#### Scenario: Missing earlier copy does not cover the group
- **WHEN** after a keeper change the earlier member's library copy is deleted and the export runs again
- **THEN** the current keeper is copied as any keeper not yet exported, and no better copy is listed for the group

#### Scenario: Earlier copy changed by another app still covers the group
- **WHEN** after a keeper change another application rewrites the earlier member's library copy, changing its size, and the export runs again
- **THEN** the plan lists that copy as changed in the library and the group's better copy, and nothing is copied

#### Scenario: Covered group re-planned without reading the library
- **WHEN** an export is planned again for a library whose groups are all covered by earlier copies
- **THEN** the plan lists them as already exported without reading any library file, and with verify it re-hashes each earlier copy

#### Scenario: Keeper set completed beside its exported file
- **WHEN** a JPEG keeper is exported and its RAW later joins it in a RAW+JPEG keeper set, and the export runs with the Lightroom profile
- **THEN** only the RAW is copied, into the JPEG's library folder with the JPEG's stem, and no better copy is listed

#### Scenario: Live Photo video joins its covered still
- **WHEN** a Live Photo's still group is in the library only through an earlier copy filed under another name and date, its video was never exported, and the export runs without `--upgrade`
- **THEN** the video is copied into the earlier copy's folder with that copy's stem, the still is not copied, its better copy is still listed, and every earlier library file is unchanged

#### Scenario: Truncated HEIC is exported with a decoder
- **WHEN** a truncated HEIC is scanned with a HEIC decoder that rejects its data (the fake decoder, and the system decoder of the machine where one is installed) and the export runs
- **THEN** the HEIC is catalogued with a placeholder, not as unreadable, and is copied into the library byte for byte
- (platform: the system-decoder half must pass on the Linux and macOS runners and is skipped visibly elsewhere)

### Requirement: Better copies offered and copied only on request
The plan, the CLI dry run and run, and the app's export panel SHALL list the better copies available: per group, its library copy and the current keeper set. Only when the user asks (`--upgrade`, or the panel's option) SHALL they be copied, into the earlier copy's folder under their own names, by the normal collision, pairing and verification rules, beside the earlier copy, which SHALL stay byte-identical at its path.

#### Scenario: CLI dry run lists better copies
- **WHEN** the CLI export dry run runs, as text and with `--json`, after the keeper of one exported group changed
- **THEN** the text says 1 better copy is available, names the group, the library copy and the better copy and mentions `--upgrade`, the JSON plan carries the same in its better copies and totals, and nothing is written

#### Scenario: Upgrade copies the better copy beside the earlier copy
- **WHEN** the export runs with `--upgrade` and sidecars on after a HEIC became the keeper of a group whose JPEG is in the library, filed in a folder other than the HEIC's own date would choose
- **THEN** the HEIC is copied into the JPEG's folder under its own name and verified, the JPEG and its sidecar stay byte-identical at their paths, no suffixed sidecar appears, and the next plan lists no better copy and copies nothing

#### Scenario: Live Photo upgrade keeps the pair
- **WHEN** a Live Photo whose JPEG still and video are in the library gets a HEIC still as keeper and is exported with `--upgrade`, once with the still's name free and once with it taken
- **THEN** the first time the HEIC is copied beside the library video with its stem and the video is not copied again, and the second time the HEIC and the video are copied together under the next free suffix

#### Scenario: RAW JPEG keeper set upgrade keeps stems
- **WHEN** a group whose small JPEG is in the library gets a DNG+JPG keeper set as keeper and is exported with `--upgrade` where the set's names are taken
- **THEN** both files are copied into the earlier copy's folder with one matching suffix, and the earlier JPEG is unchanged

#### Scenario: Export panel offers better copies
- **WHEN** the Export view shows a plan with 2 better copies, the user exports, then turns the better-copies option on and exports again
- **THEN** the panel lists "2 better copies available" with their groups, library copies and better copies, the first export copies nothing for them, the second copies both beside their earlier copies, and the settings' defaults are unchanged

### Requirement: Best of export choice
Each export SHALL offer what to export: everything (the default), the best of each stack only, or both. "Best of only" SHALL copy each stack's pick and every photo in no stack, and no other shot of a stack. The plan SHALL show the counts and bytes of each part before copying. The choice SHALL apply to that export only, and the default SHALL stay everything.

#### Scenario: Best of only
- **WHEN** the small corpus is exported with best of only
- **THEN** the library holds exactly the picks and the unstacked keepers, and no other shot of any stack

#### Scenario: Default unchanged
- **WHEN** an export is planned without choosing
- **THEN** it exports everything, as before this change

### Requirement: Both everything and the best of
"Both" SHALL export everything, and also export the best-of set (each stack's pick and every photo in no stack) under `Best of/` in the library, in the dated layout, as a library of its own.

#### Scenario: Both
- **WHEN** the small corpus is exported with both
- **THEN** the library holds every keeper in the dated layout and every pick also under `Best of/`, each copy hash-verified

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
- **WHEN** the Export view shows a plan with three files read from identical copies and unavailable files on a labelled drive
- **THEN** the summary says three files are read from identical copies because their best copy's drive is offline, and the unavailable tile names the drive to connect by its label
