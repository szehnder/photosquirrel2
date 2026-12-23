## ADDED Requirements

### Requirement: A folder that could not be read marks nothing missing
A rescan SHALL treat a folder it could not list, or an entry it could not examine, as not looked at: every catalogued file at or under that path SHALL stay as it is, SHALL NOT be marked missing, SHALL NOT be taken as the origin of a moved file, and no duplicate group or keeper SHALL change because of it. Files that are gone from folders the rescan did read SHALL be marked missing as before. A later rescan that reads the folder SHALL mark the files that are really gone.

#### Scenario: Unreadable folder keeps its files
- **WHEN** a scanned source is rescanned while one of its folders cannot be listed and a file was removed from another folder
- **THEN** no file under the unreadable folder is marked missing, they are counted as not read, the removed file is marked missing, and the duplicate groups and keepers of the files under the folder are unchanged

#### Scenario: Entry that could not be examined keeps its files
- **WHEN** a rescan cannot examine one entry of a folder that holds catalogued files at and under that entry's path
- **THEN** those files are not marked missing and the other files of the folder are compared as usual

#### Scenario: Copy of a file under an unread folder is not a move
- **WHEN** a folder cannot be listed and a copy of one of its catalogued files appears in a readable folder
- **THEN** the copy is catalogued as a new file and the file under the unread folder keeps its row

#### Scenario: Later clean scan marks truly missing files
- **WHEN** a file is removed from a folder that could not be listed, and the source is rescanned once the folder can be listed again
- **THEN** the first rescan leaves the file present and the second marks it missing

### Requirement: A failed comparison or write leaves the run incomplete
When comparing a source with the catalog fails, or writing the run's results to the catalog fails, the run SHALL record the affected sources as incomplete and SHALL name the failure in its summary, so that the run can be resumed. It SHALL NOT mark files missing for a source whose comparison failed.

#### Scenario: Failed comparison marks the source incomplete
- **WHEN** the comparison of one source with the catalog fails during a rescan
- **THEN** the run ends with that source incomplete and the failure named, none of its files is marked missing, and resuming the run completes it

#### Scenario: Failed flush marks the run incomplete
- **WHEN** writing the results of a scan to the catalog fails at the end of the run
- **THEN** the run's summary lists its sources as incomplete and names the failure
