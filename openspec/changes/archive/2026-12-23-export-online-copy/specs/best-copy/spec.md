## ADDED Requirements

### Requirement: Availability never changes the keeper
Whether a source is online SHALL NOT take part in ranking. Planning or running an export that reads a byte-identical copy in place of an offline keeper SHALL leave the group's keeper, its keeper set, its members and its reasons as they were.

#### Scenario: Offline keeper stays the keeper
- **WHEN** two scanned sources hold the same photo, the keeper's source goes away, the sources are refreshed and an export reads the copy on the other source
- **THEN** the group has the same keeper, members and reasons as before, and the copy read is not the keeper
