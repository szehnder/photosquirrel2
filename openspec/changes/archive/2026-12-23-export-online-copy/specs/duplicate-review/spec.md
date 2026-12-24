## ADDED Requirements

### Requirement: Offline copies are marked
In the group compare, a member card whose source is offline SHALL say so, and the keeper tile SHALL say when the keeper's source is offline and name the drive to connect by its volume label when one is recorded, else by the source's name. Copies on online sources SHALL carry no such mark.

#### Scenario: Offline member and keeper are marked
- **WHEN** a group's keeper is on an offline source whose volume is labelled "Backup 2014" and another member is on an online source
- **THEN** the keeper tile says the keeper is offline and to connect "Backup 2014", the keeper's member card is marked offline, and the other member's card is not
