# cli Specification

## Purpose
Makes every engine feature usable and verifiable from a terminal or script, with stable machine-readable output
and the same catalog as the desktop application.

## Requirements

### Requirement: Engine features as subcommands
The CLI SHALL provide subcommands for sources (add, list, relink, remove), scans (start, resume), status, duplicate groups (list, show, set keeper, separate, suggestions), doctor, fixtures (generate, evaluate) and updates (status, check, install, rollback), each with help text.

#### Scenario: Every subcommand has help
- **WHEN** each subcommand is run with `--help`
- **THEN** each prints a usage description and exits with status 0

### Requirement: JSON output
Every subcommand SHALL accept `--json` and then print only a single JSON document with a `schema_version` field to standard output, sending logs to standard error. Every path in it SHALL be a string (UTF-8, lossy), with the exact bytes in a `<field>_raw` field only when they are not valid UTF-8.

#### Scenario: JSON output parses
- **WHEN** sources list, status, groups list, groups show and doctor are run with `--json` on a scanned small corpus
- **THEN** each standard output parses as one JSON document containing `schema_version`

#### Scenario: JSON prints paths as strings
- **WHEN** a folder with an unreadable file is scanned with `--json`, then planned and run for cleanup with `--json` after a planned file became unsafe
- **THEN** the scan's `recent_errors[].path`, the plan's folders, the run's root and the run's `skipped[].rel_path` are strings

### Requirement: Exit codes
The CLI SHALL exit with 0 on success, 1 on operational failure, 2 on usage errors and 130 after an interrupt.

#### Scenario: Usage error exits 2
- **WHEN** the CLI is run with an unknown flag
- **THEN** it prints the usage error to standard error and exits with status 2

#### Scenario: Failure exits 1
- **WHEN** a scan is started for a source id that does not exist
- **THEN** the CLI prints the reason and exits with status 1

### Requirement: Shared data directory
The CLI SHALL use the same catalog as the application by default and SHALL accept a data directory override by flag or environment variable.

#### Scenario: Data dir override
- **WHEN** a source is added with `PHOTOSQUIRREL_DATA_DIR` set to an empty temp folder
- **THEN** the catalog is created in that folder and the default data directory is untouched

### Requirement: Scan with live progress
The scan command SHALL render the progress snapshot at most 10 times per second; with `--json` it SHALL print one JSON snapshot per line and a final summary line. With `--json`, lines of type `power` MAY appear between snapshots when the run pauses or resumes for power; no other line types SHALL appear.

#### Scenario: Scan streams JSON snapshots
- **WHEN** the small corpus is scanned with `--json`
- **THEN** every output line parses as JSON, lines are at least 100 ms apart, and the last line is a summary with status completed

### Requirement: Interrupt cancels cooperatively
An interrupt signal during a scan SHALL request cancellation, wait for in-flight results to be flushed and exit with status 130, leaving a resumable run.

#### Scenario: Ctrl-C cancels scan
- **WHEN** an interrupt is sent to a running scan of the medium corpus
- **THEN** the CLI exits with status 130 within 1 s and the run is cancelled

#### Scenario: Resume an interrupted run
- **WHEN** the scan command is run with `--resume` after a cancelled run
- **THEN** it continues the same run id and completes without re-reading finished files

### Requirement: Group inspection and overrides
The groups command SHALL list groups with member counts and reclaimable bytes, show a group's members with their join reasons and the keeper reasons, and set a keeper or separate a member.

#### Scenario: Groups explain keeper
- **WHEN** a group of the scanned small corpus is shown
- **THEN** the output lists each member's path, edge kind and distances, and the keeper's reasons

#### Scenario: Set keeper from CLI
- **WHEN** the set keeper command chooses another member of a group
- **THEN** showing the group lists that member as keeper with reason "chosen by you"

### Requirement: Doctor report
The doctor command SHALL report the application version, data directory, catalog schema version, per-format decoder availability (HEIC, AVIF, poster frames) with the decoder used or the reason and fix for the detected system, any decoder override in force, keychain availability, the configured LLM provider, and the update mode, installation kind and last update check, without sending any network request.

#### Scenario: Doctor lists decoders
- **WHEN** doctor is run with `--json` with the HEIC decoder forced unavailable
- **THEN** the output reports HEIC unavailable with a reason, fix steps for the detected system and the override in force, AVIF available, the data directory and the catalog schema version, and no network connection is opened

#### Scenario: Doctor reports update state offline
- **WHEN** doctor is run with `--json` on a fake per-user installation with mode notify and a recorded check
- **THEN** the output has the update mode, the installation kind, whether it can update itself and the last check time and result, and no network connection is opened

### Requirement: Corpus evaluation
The fixtures evaluate command SHALL score the current catalog's groups against a truth file and exit non-zero when any ADR-0025 gate is not met.

#### Scenario: Evaluate fails below gate
- **WHEN** evaluate is run against a truth file whose groups were deliberately altered to force precision below 0.995
- **THEN** it prints precision, recall and keeper accuracy and exits with status 1

### Requirement: Non-interactive confirmations
Commands that need confirmation (for example removing a source) SHALL prompt only on an interactive terminal, and otherwise MUST refuse unless `--yes` is given.

#### Scenario: Non-interactive needs yes
- **WHEN** source removal is run with standard input not a terminal and without `--yes`
- **THEN** nothing is removed and the CLI exits with status 1 explaining that `--yes` is required

### Requirement: Power pause is reported
When a foreground scan pauses or resumes for power, the CLI SHALL print one line on standard error saying so and
how to override it, SHALL mark its progress line as paused on battery and, with `--json`, SHALL print one NDJSON
line of type `power` per transition with the event, the run id and the time. While a run is paused, JSON
snapshots SHALL be printed at most once every 5 seconds.

#### Scenario: Power pause JSON lines
- **WHEN** a `--json` scan pauses for battery and later resumes on mains power
- **THEN** every line parses as JSON, a `power` line with event `paused_on_battery` and the run id precedes the paused snapshots, a `power` line with event `resumed_on_mains` follows them, and the last line is a summary with status completed

#### Scenario: Paused snapshots throttled
- **WHEN** a `--json` scan stays paused for battery for 12 seconds
- **THEN** at most four snapshot lines are printed during the pause and each has status paused

#### Scenario: Power pause on stderr
- **WHEN** a scan without `--json` and without a terminal pauses for battery
- **THEN** standard error has a line saying the scan is paused because the computer is on battery power and naming `--ignore-battery`, printed within a second of the pause and not repeated while the pause lasts

#### Scenario: Status shows power pause
- **WHEN** `scan status` is run in another terminal while a CLI scan is paused for battery
- **THEN** its live entry reports the run as paused on battery power

### Requirement: Interrupt while paused
An interrupt signal during a scan that is paused, for power or by request, SHALL cancel it exactly as for a running scan: exit status 130 and a resumable run.

#### Scenario: Ctrl-C while paused on battery
- **WHEN** an interrupt is sent to a CLI scan paused for battery
- **THEN** the CLI exits with status 130 within 1 s, the run is cancelled, and `scan --resume` completes it

### Requirement: Scan summary names undecodable photos
When a scan ends with photos that have no preview because their decoder is missing, the scan command SHALL print, after the counts, one line per format with the count and reason, then how to enable previews; with `--json` the summary SHALL carry the same per-format counts, reasons and fixes. When the decoder is available but files still wait, it SHALL say to rescan.

#### Scenario: Summary explains HEIC without a decoder
- **WHEN** a folder with 3 HEIC photos is scanned with the HEIC decoder forced unavailable
- **THEN** the text summary says 3 HEIC photos have no preview, gives the reason and the fix steps for the detected system, and the `--json` summary has the same count, reason and steps

#### Scenario: No notice when every photo is decoded
- **WHEN** the small corpus, which holds no HEIC, is scanned
- **THEN** neither the text nor the `--json` summary mentions undecodable photos

### Requirement: Preview status and fill in
`photosquirrel-cli previews status` SHALL report the placeholder count by format and reason, and how many can be filled in now. `previews fill [--format F]` SHALL run the Fill in previews job with progress on stderr, Ctrl-C handling like `scan`, and a summary. Both SHALL support `--json`.

#### Scenario: Status counts by reason
- **WHEN** `previews status --json` runs on a catalog with 4 HEIC files waiting for a missing decoder and 1 damaged JPEG
- **THEN** the JSON lists heic/decoder_missing 4 with fillable 0, and jpeg/unreadable 1 with fillable 0

#### Scenario: Fill one format
- **WHEN** `previews fill --format heic --json` runs after a HEIC decoder became available
- **THEN** only HEIC placeholders are re-decoded, and the summary reports filled, skipped offline and failed counts

### Requirement: Third-party decoder diagnostics hidden by default
Unless `RUST_LOG` is set, the CLI and the application SHALL log warnings and errors of PhotoSquirrel's own crates and SHALL hide warnings of the third-party EXIF and RAW decoders (nom-exif, rawler), showing only their errors. When `RUST_LOG` is set it SHALL replace this default.

#### Scenario: Lens database warnings are hidden by default
- **WHEN** a folder with a Canon RAW fixture whose lens is not in rawler's lens table is scanned with `RUST_LOG` unset
- **THEN** standard error contains no "No lens definition found" line and the scan exits with 0

#### Scenario: RUST_LOG shows them again
- **WHEN** the same folder is scanned with `RUST_LOG=rawler=warn`
- **THEN** standard error contains the "No lens definition found" warning

#### Scenario: The default filter keeps errors and our own warnings
- **WHEN** the default log filter is evaluated
- **THEN** rawler and nom-exif warnings are disabled, their errors are enabled, and warnings of `ps_scan` are enabled

### Requirement: Scan summary counts damaged files
When a scan ends with damaged files on its sources (catalogued as could not be read), the scan command SHALL print, after the counts, a line with their number, saying they are copied as is and to keep the original until they are checked, and pointing to `report`; with `--json` the summary SHALL carry the count as `damaged`.

#### Scenario: Summary names a damaged RAW
- **WHEN** a folder with one cut CR2 and two intact JPEGs is scanned
- **THEN** the text summary says 1 damaged file and points to `report`, and the `--json` summary has `damaged` 1 and `errors` 1

#### Scenario: No damaged line for intact files
- **WHEN** the small corpus is scanned
- **THEN** the text summary has no damaged line and the `--json` summary has `damaged` 0

### Requirement: Groups filtered by insight
The groups list command SHALL accept the Duplicates list's insight filters (category, people, children, pets, not described yet), a pet kind and a people count range, and an unreviewed filter, and its JSON output SHALL report the matching group count and how many of them are reviewed, alongside the totals.

#### Scenario: CLI lists groups with pets
- **WHEN** insights are stored for the scanned small corpus and the groups list command runs with the pets filter and JSON output
- **THEN** it lists exactly the groups that contain pets and reports their count as matching, with the total group count unchanged

#### Scenario: CLI lists undescribed groups
- **WHEN** no AI queue has run and the groups list command runs with the not-described-yet filter
- **THEN** every group is listed and matching equals the total

### Requirement: Suggestions explained
The suggestions command's JSON output SHALL give each suggestion a reason kind (capture time, sub-second, camera serial, camera model, two camera originals or frame) and the same plain-words explanation the app shows, and the explain command SHALL print that explanation for a pair that is a suggestion.

#### Scenario: Suggestion JSON carries the explanation
- **WHEN** the suggestions command runs with JSON output on the scanned small corpus
- **THEN** each burst pair has reason kind capture time and an explanation that names its time difference

#### Scenario: Explain prints the reason
- **WHEN** the explain command runs on the two files of a burst pair taken N seconds apart
- **THEN** it prints "Look the same, but taken N s apart" with both distances and their limits

### Requirement: Exclude and include groups from the CLI
`groups exclude <group>` SHALL exclude the group as the review does, with an optional `--reason`, and `groups include <group>` SHALL include it again. `groups list --json` SHALL report, for every group, whether it is excluded. Neither command SHALL change any file.

#### Scenario: Exclude a group from the CLI
- **WHEN** `groups exclude` is run on a group of the small corpus with `--reason "not ours"`
- **THEN** `groups list --json` reports that group as excluded and reviewed, `report excluded` counts its copies under excluded by you, and no file changed

#### Scenario: Include a group from the CLI
- **WHEN** `groups include` is run on that group
- **THEN** `groups list --json` reports it as not excluded and its copies are no longer excluded

### Requirement: Stacks from the CLI
`stacks list` SHALL list the stacks with their shots, pick and reasons, using the settings' thresholds unless `--window` or `--similarity` is given, and `--json` SHALL report them in the standard envelope. `stacks pick <file>` SHALL make that shot its stack's pick, and `stacks take-out <file>` SHALL take its group out of its stack. `export run --best-of only|both` SHALL export as the app's best-of choice does, and `report` SHALL count not picked files. None of these SHALL change a source file.

#### Scenario: List stacks as JSON
- **WHEN** `stacks list --json` is run on the scanned small corpus
- **THEN** every stack is listed with its shots in time order, exactly one pick, its reasons and the thresholds used

#### Scenario: Thresholds from the command line
- **WHEN** `stacks list --similarity loose --window 10` is run
- **THEN** the stacks are those of these thresholds, and the settings file is unchanged

#### Scenario: Pick from the CLI
- **WHEN** `stacks pick` is run on a shot that is not its stack's pick
- **THEN** `stacks list --json` reports it as the pick with the reason "Picked by you"

#### Scenario: Best-of export from the CLI
- **WHEN** `export run --best-of only` is run on the small corpus
- **THEN** the library holds exactly the picks and the unstacked keepers, and `report` counts the rest under not picked

### Requirement: Update commands
The CLI SHALL provide:
- `update status`: mode, installation kind, the last check, and ready, kept and pending-trial versions, with no network.
- `update check`: one check, whatever the mode.
- `update install`: download, verify and install when no PhotoSquirrel program is running.
- `update rollback`: the guarded rollback.

A scan, export or other command SHALL NEVER check for updates.

#### Scenario: Update status works offline
- **WHEN** `update status --json` is run with the network unavailable
- **THEN** it exits 0 with the mode, installation kind, installed version and update history, and opens no connection

#### Scenario: Update check reports an available version
- **WHEN** `update check --json` is run with mode off against a test server serving a validly signed manifest for a newer version
- **THEN** it exits 0 reporting the available version, its notes address and whether this installation can install it, and the mode is still off

#### Scenario: Install refused while the app runs
- **WHEN** `update install --yes` is run while the application of the same installation is running
- **THEN** it exits 1 with "quit PhotoSquirrel first" and no installed file has changed

#### Scenario: Install refused for a package-managed installation
- **WHEN** `update install --yes` is run on a Debian-package installation with an update available
- **THEN** it exits 1, names the verified package file it saved and prints the `sudo apt install` command

#### Scenario: Scans never check for updates
- **WHEN** a scan, groups list and export plan are run with mode automatic and the update transport recorded
- **THEN** no update request was made

### Requirement: The sources list re-checks every source
`sources` SHALL re-check every source's root on each call and report the current status, so a drive plugged in since the last call is listed online. It SHALL do so even when another process owns the catalog (the status is reported, not stored). It SHALL NOT change any file.

#### Scenario: Sources list rechecks every source
- **WHEN** a source's root is removed, `sources` is run, the root comes back and `sources` is run again
- **THEN** the first listing shows the source offline and the second online

### Requirement: Drive summary from the CLI
The CLI SHALL provide `sources summary [SOURCE]`, printing for every source, or the one named, its one-line statement and breakdown, and with `--json` the counts and bytes of every part, the other sources, the verdict and the library the figures are about. It SHALL read no source and SHALL work while sources are offline. An unknown source SHALL fail with exit code 1.

#### Scenario: Sources summary answers from the catalog
- **WHEN** three scanned sources are summarized, first as folders of one volume and then as three drives that are not connected
- **THEN** the JSON counts every photo once per source, folders of one volume are never copies elsewhere for each other, the three offline drives report the photos they share byte for byte, one source can be asked for alone as text, and an unknown source exits with 1
