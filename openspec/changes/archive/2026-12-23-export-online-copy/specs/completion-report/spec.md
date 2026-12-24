## ADDED Requirements

### Requirement: Copies read in place of an offline keeper are accounted for by content
After an export read a byte-identical copy in place of an offline keeper, the keeper SHALL be exported and the copy read SHALL be covered, both with the library path, whatever file the ledger names; the offline source SHALL count the keeper as accounted for. A cleanup plan SHALL treat the copy read like any covered file.

#### Scenario: Keeper and the copy read are both accounted for
- **WHEN** an export read an identical online copy for an offline keeper and dispositions are derived
- **THEN** the keeper is exported and the copy read is covered, both with the library path of that copy, and a resized member of the group is covered too

#### Scenario: Cleanup after an export from a copy
- **WHEN** two scanned sources hold the same photo, the keeper's source goes away, the export reads the copy on the other source and a cleanup of that source is planned and run
- **THEN** the report counts no pending file, the plan lists the copy read, the run moves it into quarantine after re-hashing it against the library copy, and the library copy still has the keeper's bytes
