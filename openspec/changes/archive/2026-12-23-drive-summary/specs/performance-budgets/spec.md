## ADDED Requirements

### Requirement: Drive summary budget
The drive summary SHALL have a budget, `drive-summary`: the time to compute every source's summary from the catalog on 1M files in three sources on three drives with 100,000 duplicate groups across sources and a ledger of verified library copies. It SHALL run off the interface thread.

#### Scenario: Drive summary within budget
- **WHEN** the drive summary benchmark summarizes a generated 1M-file catalog of three sources
- **THEN** the time is reported as the `drive-summary` measurement and is within its budget
