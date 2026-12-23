## ADDED Requirements

### Requirement: Drive summary from the CLI
The CLI SHALL provide `sources summary [SOURCE]`, printing for every source, or the one named, its one-line statement and breakdown, and with `--json` the counts and bytes of every part, the other sources, the verdict and the library the figures are about. It SHALL read no source and SHALL work while sources are offline. An unknown source SHALL fail with exit code 1.

#### Scenario: Sources summary answers from the catalog
- **WHEN** three scanned sources are summarized, first as folders of one volume and then as three drives that are not connected
- **THEN** the JSON counts every photo once per source, folders of one volume are never copies elsewhere for each other, the three offline drives report the photos they share byte for byte, one source can be asked for alone as text, and an unknown source exits with 1
