# performance-budgets Specification

## Purpose
Keeps PhotoSquirrel fast by measuring every performance budget, recording a baseline and failing builds that
exceed a budget or regress noticeably, and by making sure every specified scenario has a test.

## Requirements

### Requirement: Every budget defined
The budgets file SHALL contain one entry with a name, metric, upper bound, unit, owning change and measurement source for each ADR-0026 budget, with idle memory as amended by ADR-0123: gallery scroll p95 (8.3 ms), first gallery frame (600 ms), cold start (400 ms), idle memory (320 MB), catalog insert (50k rows/s), 1M ID list (300 ms), no-change rescan (4 s), analysis (150 files/s), hashing (0.3 ms), near-duplicate lookup (1 ms) and control latency (250 ms).

#### Scenario: All ADR budgets defined
- **WHEN** the budgets file is parsed
- **THEN** it has an entry for each of the eleven ADR-0026 budgets with a positive bound and a source

#### Scenario: List shows every budget
- **WHEN** the bench list command runs
- **THEN** it prints one line per budget with its bound, unit and owning change

### Requirement: Absolute budgets checked locally
The local check SHALL measure every selected budget and fail, naming the budget, the measured value and the bound, when a measurement exceeds its bound or no measurement was produced.

#### Scenario: Absolute budget exceeded fails
- **WHEN** a measurement of 450 ms is evaluated locally against a 400 ms budget
- **THEN** the check fails with a message naming the budget, 450 and 400

#### Scenario: Missing measurement fails
- **WHEN** a selected budget's source prints no measurement
- **THEN** the check fails and names that budget

### Requirement: Regressions caught
A measurement more than 15% worse than the recorded baseline, and worse by more than 5% of the budget's bound, SHALL fail the check in both local and CI modes (ADR-0057).

#### Scenario: Regression detected
- **WHEN** a measurement of 48 ms is evaluated against a baseline of 40 ms in CI mode
- **THEN** the check fails with a message naming the benchmark, both values and 20%

#### Scenario: Small difference is noise
- **WHEN** a measurement of 61.95 ms is evaluated against a baseline of 53.11 ms for a 250 ms budget
- **THEN** the check passes, because the 8.84 ms difference is under 5% of the bound, and a measurement of 70 ms fails

### Requirement: CI mode
CI mode SHALL check only relative regressions and SHALL skip measurements that need a window or display.

#### Scenario: CI mode checks regressions only
- **WHEN** a measurement above its absolute bound but within 15% of its baseline is evaluated in CI mode
- **THEN** the check passes, and application window measurements are not run

### Requirement: Baseline recording
The update-baseline option SHALL write the current measurements to the baseline file, keeping entries for budgets that were not measured.

#### Scenario: Baseline update writes values
- **WHEN** the baseline is updated with measurements for two of eleven budgets
- **THEN** the baseline file holds the two new values and the other nine unchanged

### Requirement: All budgets met before release
On the reference machine, the full local check SHALL pass for every budget before a release is tagged, and the resulting baseline SHALL be committed.

#### Scenario: All budgets within limits
- **WHEN** the full local check runs on the reference machine at the release candidate
- **THEN** it reports all eleven ADR budgets met and exits with status 0

### Requirement: Scenario coverage enforced
Every scenario of an archived specification SHALL have a test named after its capability and title; the coverage check SHALL fail and list the missing test names otherwise.

#### Scenario: Missing scenario test
- **WHEN** an archived spec has one scenario with a matching test and one without
- **THEN** the coverage check fails and lists only the missing test name

### Requirement: TIFF decode budgets
The TIFF analysis decode SHALL have two budgets: the median analysis decode plus grid thumbnail of a 12 MP 16-bit LZW TIFF from memory on one core, and the working memory of a streamed decode of a 24 MP 16-bit TIFF.

#### Scenario: TIFF analysis decode within budget
- **WHEN** the TIFF decode benchmark runs single-threaded on 12 MP 16-bit LZW TIFF fixtures
- **THEN** the median per-file time is reported as a budget measurement and is within its budget

#### Scenario: Streamed TIFF decode memory within budget
- **WHEN** a 24 MP 16-bit TIFF is decoded through a reader
- **THEN** the decoder's working memory is reported as a budget measurement and is within its budget

### Requirement: Excluded view budget
The Excluded view SHALL have a budget, `excluded-view-open`: the time from the request for the first page and every chip count to both being available, on a catalog of 1M files with 200,000 excluded.

#### Scenario: Excluded view open within budget
- **WHEN** the Excluded view benchmark opens a generated 1M-file catalog with 200,000 excluded files
- **THEN** the time to the first page and all chip counts is reported as a budget measurement and is within its budget

### Requirement: Duplicates list reload budget
The Duplicates list SHALL have a budget, `duplicates-list-reload`: the time to list the groups again after a change that leaves the groups themselves unchanged (a group marked reviewed, a filter changed, an AI insight stored), on a catalog of 1M files with 100,000 groups of 3 and an AI insight for every keeper, both without and with an AI filter.

#### Scenario: Duplicates list reload within budget
- **WHEN** the Duplicates list benchmark marks a group reviewed and lists again, and lists with "contains people", on a generated 1M-file catalog with 100,000 groups
- **THEN** both list times are reported as budget measurements and are within their budget

### Requirement: Stacks budgets
Stacks SHALL have three budgets: `stacks-compute`, the time to compute every stack and pick on a catalog of 1M files; `stacks-retune`, the time to recompute them after a threshold change on 100,000 photos; and `shot-quality-fill`, the time to fill in the shot-quality scores of 100,000 photos from stored thumbnails. All three SHALL run off the interface thread.

#### Scenario: Stacks computed within budget
- **WHEN** the stacks benchmark computes stacks on a generated 1M-file catalog
- **THEN** the time is reported as the `stacks-compute` measurement and is within its budget

#### Scenario: Retune within budget
- **WHEN** the benchmark changes the similarity on 100,000 photos
- **THEN** the time to the new stacks is reported as the `stacks-retune` measurement and is within its budget

#### Scenario: Shot quality filled within budget
- **WHEN** the benchmark fills in shot quality for 100,000 stored thumbnails
- **THEN** the time is reported as the `shot-quality-fill` measurement and is within its budget

### Requirement: Drive summary budget
The drive summary SHALL have a budget, `drive-summary`: the time to compute every source's summary from the catalog on 1M files in three sources on three drives with 100,000 duplicate groups across sources and a ledger of verified library copies. It SHALL run off the interface thread.

#### Scenario: Drive summary within budget
- **WHEN** the drive summary benchmark summarizes a generated 1M-file catalog of three sources
- **THEN** the time is reported as the `drive-summary` measurement and is within its budget
