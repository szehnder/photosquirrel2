## ADDED Requirements

### Requirement: The drive summary agrees with the report
The drive summary's library figures SHALL be derived by the same rules as the completion report for the same library: per source, its photos in the library with their own bytes are the report's exported files, those in the library through their group's best copy are its covered files, its excluded clutter is the report's excluded files, and its photos outside the library are the report's pending files, each photo counted once.

#### Scenario: Drive summary agrees with the report
- **WHEN** a catalog with exported, covered, excluded and pending files on two sources is reported and summarized
- **THEN** every source's summary figures equal the report's counts for it, and both name the same library
