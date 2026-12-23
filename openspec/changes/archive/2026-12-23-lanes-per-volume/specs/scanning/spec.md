## RENAMED Requirements

- FROM: `### Requirement: Adaptive per-source I/O lanes`
- TO: `### Requirement: Adaptive per-volume I/O lanes`

## MODIFIED Requirements

### Requirement: Adaptive per-volume I/O lanes
Sources on the same volume SHALL share one lane, read one source after the other; a source whose volume has no identity SHALL have a lane of its own. A lane SHALL have 1 to 16 reader threads, starting at 8 for solid-state devices and 2 for rotational or unknown devices, growing while throughput improves by more than 10% and shrinking when latency rises; files within a lane SHALL be read in directory order. A source that goes away SHALL NOT stop the other sources of its lane.

#### Scenario: Lane starts by device class
- **WHEN** a scan starts on one source detected as solid-state and one of unknown type
- **THEN** their lanes start with 8 and 2 readers respectively

#### Scenario: Lane grows while throughput improves
- **WHEN** a simulated device whose throughput rises with concurrency up to 6 readers is scanned
- **THEN** its lane settles between 5 and 7 readers

#### Scenario: Lane shrinks on latency rise
- **WHEN** a simulated rotational device whose latency doubles above 2 readers is scanned starting at 4
- **THEN** its lane shrinks to at most 2 readers

#### Scenario: Sources on one volume share a lane
- **WHEN** two folders of one volume of unknown device type are scanned as two sources with a file layer that counts open files
- **THEN** never more than 2 files are open at once, the sources never report readers at the same time, the second source's files are read after the first's, and both sources complete

#### Scenario: Sources without a volume identity keep their own lanes
- **WHEN** two sources whose volumes have no identity are scanned
- **THEN** both report readers at the same time

#### Scenario: Lost source does not stop its lane
- **WHEN** two sources share a lane and the root of the first goes away while its files are read
- **THEN** the first source is offline and incomplete, and every file of the second is processed
