## ADDED Requirements

### Requirement: Folders not read are named in the run summary
The summary of a scan SHALL name, per source, the folders and entries the scan could not read (the first 50) and their total, in the stored summary, in the command line's scan summary and its JSON output, and the dashboard's run summary SHALL say how many there were and that their photos were left as they are.

#### Scenario: Summary names the folders not read
- **WHEN** a scan cannot list two folders of a source
- **THEN** the run's summary lists both paths under that source with a total of two, and a scan in which every folder was read lists none

#### Scenario: Scan JSON names the folders not read
- **WHEN** the command line scans a source one of whose folders cannot be listed, with JSON output
- **THEN** the output names that folder under the source and the text output says its photos were left as they are

#### Scenario: Dashboard says folders were not read
- **WHEN** a completed run could not read three folders
- **THEN** the run summary shows a notice that says three folders could not be read and that their photos were left as they are
