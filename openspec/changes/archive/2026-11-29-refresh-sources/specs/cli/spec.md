## ADDED Requirements

### Requirement: The sources list re-checks every source
`sources` SHALL re-check every source's root on each call and report the current status, so a drive plugged in since the last call is listed online. It SHALL do so even when another process owns the catalog (the status is reported, not stored). It SHALL NOT change any file.

#### Scenario: Sources list rechecks every source
- **WHEN** a source's root is removed, `sources` is run, the root comes back and `sources` is run again
- **THEN** the first listing shows the source offline and the second online
