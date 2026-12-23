## ADDED Requirements

### Requirement: A scan never files another drive under a source
A scan started while another volume is at a source's root SHALL leave that source's catalogued files as they are: none marked missing, none added, no group or keeper changed. The run SHALL report the source as not scanned.

#### Scenario: Rescan with another drive at the path marks nothing missing
- **WHEN** a scanned source's root holds other files on a volume with another identifier and a scan of it is started
- **THEN** the run completes with that source incomplete, every catalogued file of it is still present, and no file of the other drive is catalogued
