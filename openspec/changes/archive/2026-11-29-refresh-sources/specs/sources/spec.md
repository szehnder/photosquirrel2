## ADDED Requirements

### Requirement: A reconnected source goes online without a restart
Refreshing the sources SHALL re-check every source's root and SHALL mark a source online when its root is a folder on the volume the source was added from, whatever its status was before. A scan SHALL be startable on it. An empty mount point of another volume SHALL stay offline.

#### Scenario: Reconnected source goes online on refresh
- **WHEN** a source's root is removed, sources are refreshed, the root comes back and sources are refreshed again
- **THEN** the source is offline after the first refresh and online after the second

#### Scenario: Empty mount point of another volume stays offline
- **WHEN** a source's recorded volume differs from the volume now at its root
- **THEN** a refresh leaves the source offline

#### Scenario: Reconnected source can be scanned
- **WHEN** a source that was offline is reachable again and a scan of it is started without a refresh
- **THEN** the run starts, the source is online and its files are scanned

### Requirement: Checking a root is bounded
Checking a source's root SHALL wait at most the configured limit (5 seconds by default) and SHALL count an unanswered check as offline. Roots SHALL be checked in parallel. A check already running for a root SHALL be joined, not repeated, and not read as the root being offline.

#### Scenario: Hung root is offline within the limit
- **WHEN** the check of one source's root stalls longer than the limit
- **THEN** a refresh returns after about the limit with that source offline and the others as they are

#### Scenario: Hung root is not checked twice
- **WHEN** a refresh is repeated while the first check of a root is still stalled
- **THEN** the root is offline at the limit and no second check of it is started

#### Scenario: Overlapping refreshes share one check
- **WHEN** two refreshes run at the same time and the root answers within the limit
- **THEN** both report the source online and the root was checked once

#### Scenario: A panicking check reads offline then recovers
- **WHEN** the check of a root panics and the next check succeeds
- **THEN** the first reads offline at once and the next reads online

#### Scenario: Slow root is waited for longer when a scan starts
- **WHEN** a root answers after the refresh limit but within the scan-start limit
- **THEN** the scan starts and scans that source

#### Scenario: Timeout during a scan keeps the stored status
- **WHEN** a refresh during a running scan gets no answer from an online source in time
- **THEN** the source stays online, while a definite "not there" answer still marks it offline
