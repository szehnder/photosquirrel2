# completion-report Specification

## Purpose
Answers "is this drive fully accounted for?" by deriving, for every catalogued file, whether it is safely in the
library, covered by a better copy, deliberately excluded, still pending, unreadable or missing.

## Requirements

### Requirement: Derived dispositions
Every catalogued file SHALL have exactly one disposition derived from the catalog and the export ledger, never set by hand: exported (this file was copied out), covered (its group's keeper, or an earlier member of its group, was exported), excluded (by the classifier or the user, or a copy of an excluded keeper, with reason), not picked (left out by a best-of export), pending (a keeper or candidate not yet exported), unreadable (failed after retries) or missing (gone from the source).

#### Scenario: Dispositions derived after export
- **WHEN** the small corpus is scanned and fully exported
- **THEN** every keeper is exported, every other group member is covered, every expected junk file is excluded and none is pending

#### Scenario: Covered requires exported keeper
- **WHEN** a group's keeper has not been exported and no other member of the group has a library copy
- **THEN** every member of that group is pending, not covered

#### Scenario: Excluded keeper excludes its group
- **WHEN** the user excludes the keeper of a duplicate group and the rest is exported
- **THEN** every copy in that group is excluded by the user and none is pending

#### Scenario: Shots not picked after a best-of export
- **WHEN** the small corpus is exported with best of only
- **THEN** every member of a stacked group that is not the pick is not picked, none of them is pending, and the report counts them under not picked

### Requirement: Ledger checks the library
Exported and covered dispositions SHALL depend on the library copy still existing with its recorded size; a verify option SHALL re-hash library copies, and a missing or mismatching copy SHALL turn the affected files back to pending.

#### Scenario: Deleted library copy becomes pending
- **WHEN** an exported file is deleted from the library and the report is refreshed
- **THEN** the keeper and its group members are pending

#### Scenario: Verify detects altered copy
- **WHEN** a library copy's bytes are altered and the report runs with verify
- **THEN** that keeper is pending and the report lists the mismatch

### Requirement: Report per source and folder
The completion report SHALL show, per source and per folder, the count and bytes of each disposition, and excluded files broken down by reason.

#### Scenario: Report per folder
- **WHEN** the report for a corpus drive is opened
- **THEN** each folder row shows counts and bytes per disposition that sum to the folder's totals

#### Scenario: Excluded reasons summarized
- **WHEN** the report for the small corpus is opened
- **THEN** excluded files are broken down by reason and the breakdown sums to the excluded count

### Requirement: Fully accounted badge
A source or folder with no pending and no unreadable files SHALL show "100% accounted for"; otherwise it SHALL show the pending and unreadable counts.

#### Scenario: Fully accounted badge
- **WHEN** every keeper of a corpus drive has been exported
- **THEN** that drive shows "100% accounted for"

#### Scenario: Pending blocks badge
- **WHEN** one keeper of that drive is not exported
- **THEN** the drive shows 1 pending instead of the badge

### Requirement: Drill down
Selecting a disposition count SHALL list the files behind it in the gallery with their reasons.

#### Scenario: Drill into pending files
- **WHEN** the user clicks the pending count of a folder
- **THEN** the gallery shows exactly the pending files of that folder

### Requirement: Disposition everywhere
The inspector SHALL show each file's disposition and its library path when exported or covered, and the gallery SHALL filter by disposition.

#### Scenario: Inspector shows disposition
- **WHEN** a covered duplicate is selected after export
- **THEN** the inspector shows covered and the library path of its keeper's copy

### Requirement: CLI report
The CLI report command SHALL print the same per-source and per-folder figures as the application, with `--json`, and exit 0 whether or not the source is fully accounted for.

#### Scenario: CLI report matches UI
- **WHEN** the CLI report runs with `--json` for a corpus drive
- **THEN** its counts and bytes per disposition equal those shown in the Reports view

### Requirement: Groups covered by an earlier copy
When no file of a group's keeper set has a valid library copy but another member of the group has one, the members with that copy SHALL be exported, the members ranked below the best-ranked of them SHALL be covered by it, and the keeper set and every member ranked above it SHALL be superseded: not accounted for and never eligible for cleanup. A keeper set with only some of its files in the library SHALL leave the group pending.

#### Scenario: Better copy not in the library is not accounted for
- **WHEN** a source's only group gets a new keeper after its JPEG was exported, and the report is refreshed
- **THEN** the JPEG is exported, a member ranked below it is covered with the JPEG's library path, the new keeper is superseded with the JPEG's library path, the source's badge reads "1 better copy not in the library yet" and is not fully accounted for, and after `export run --upgrade` copies the keeper it is exported and every other member covered

### Requirement: Better copies not in the library are reported
Reports (CLI text and `--json`, the Reports view and the inspector) SHALL show superseded files as their own line, "better copy not in the library yet", with a pointer to `export run --upgrade`; once the better copy is exported the group follows the usual rules.

#### Scenario: Reports name better copies not in the library
- **WHEN** a HEIC original decoded at last becomes the keeper of a group whose resized JPEG from another source is in the library, and `report` runs in text and with `--json`
- **THEN** the HEIC's source lists "1 better copy not in the library yet" with a pointer to `export run --upgrade`, its `counts.files.superseded` is 1 and `fully_accounted` is false, and the inspector's reason for the HEIC does not call the JPEG its best copy

#### Scenario: Partly exported keeper set stays pending
- **WHEN** the JPEG of a RAW+JPEG keeper set is in the library and the RAW is not
- **THEN** every member of the group is pending until the RAW is exported

### Requirement: Damaged files flagged as at risk
Reports (CLI text and `--json`, the Reports view) SHALL count, per source and folder, the files catalogued as could not be read, without changing their disposition. The badge SHALL add the count ("100% accounted for, 1 damaged"), and the source SHALL say the photo may be incomplete and to keep the original until it is checked, listing the files.

#### Scenario: Exported damaged RAW is still flagged
- **WHEN** a source with one cut CR2 and two intact JPEGs is fully exported and `report` runs in text and with `--json`
- **THEN** the cut CR2 is exported, the badge reads "100% accounted for, 1 damaged", the text names its path with the keep-the-original hint, and `counts.damaged` is 1 with the path in `damaged_files`

#### Scenario: Reports view drills into damaged files
- **WHEN** the Reports view shows that source and the user chooses its damaged count
- **THEN** the gallery shows exactly the cut CR2

### Requirement: Not picked disposition
A member of a stacked group that is not its stack's pick SHALL be not picked when the library's last export was of the best of each stack only, under the thresholds that export used, and no member of its group is in the library. Once an export of everything has copied its group, it SHALL be exported or covered.

#### Scenario: Not picked shots are exported by a full export
- **WHEN** the small corpus was exported with best of only and then with everything
- **THEN** no file is not picked, and every shot that was not picked is exported or covered

### Requirement: Copies read in place of an offline keeper are accounted for by content
After an export read a byte-identical copy in place of an offline keeper, the keeper SHALL be exported and the copy read SHALL be covered, both with the library path, whatever file the ledger names; the offline source SHALL count the keeper as accounted for. A cleanup plan SHALL treat the copy read like any covered file.

#### Scenario: Keeper and the copy read are both accounted for
- **WHEN** an export read an identical online copy for an offline keeper and dispositions are derived
- **THEN** the keeper is exported and the copy read is covered, both with the library path of that copy, and a resized member of the group is covered too

#### Scenario: Cleanup after an export from a copy
- **WHEN** two scanned sources hold the same photo, the keeper's source goes away, the export reads the copy on the other source and a cleanup of that source is planned and run
- **THEN** the report counts no pending file, the plan lists the copy read, the run moves it into quarantine after re-hashing it against the library copy, and the library copy still has the keeper's bytes

### Requirement: The drive summary agrees with the report
The drive summary's library figures SHALL be derived by the same rules as the completion report for the same library: per source, its photos in the library with their own bytes are the report's exported files, those in the library through their group's best copy are its covered files, its excluded clutter is the report's excluded files, and its photos outside the library are the report's pending files, each photo counted once.

#### Scenario: Drive summary agrees with the report
- **WHEN** a catalog with exported, covered, excluded and pending files on two sources is reported and summarized
- **THEN** every source's summary figures equal the report's counts for it, and both name the same library
