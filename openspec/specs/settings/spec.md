# settings Specification

## Purpose
Stores the user's preferences durably and safely, shared by the desktop application and the CLI, with
local-first defaults and never any secrets on disk.

## Requirements

### Requirement: Persistent settings file
Settings SHALL be stored in a human-readable, versioned file in the per-user configuration directory, shared by the application and the CLI, and SHALL persist across restarts.

#### Scenario: Settings persist across restart
- **WHEN** the user changes the theme and the preview cache cap and restarts the application
- **THEN** both values are restored and the CLI reports the same values

### Requirement: Local-first defaults
Default settings SHALL select the local LM Studio provider at `http://localhost:1234/v1`, leave the AI queue stopped, disable hosted-provider consent, leave the update mode undecided, and use the ADR thresholds (200 px minimum side, 120,000 minimum pixels, 2 s minimum video, 4 GB preview cache).

#### Scenario: Defaults are local
- **WHEN** settings are read from an empty configuration directory
- **THEN** the provider is LM Studio at `http://localhost:1234/v1`, hosted consent is off, the update mode is undecided and the thresholds equal the ADR defaults

### Requirement: No secrets in settings
The settings file MUST NOT contain API keys or other secrets.

#### Scenario: No secrets in settings file
- **WHEN** an API key is entered for a hosted provider and settings are saved
- **THEN** the settings file does not contain the key string

### Requirement: Validation
Settings changes SHALL be validated before saving; invalid values (for example a negative cache cap or a non-executable poster-frame tool path) SHALL be rejected with a message and MUST NOT be saved.

#### Scenario: Invalid value rejected
- **WHEN** the user enters a preview cache cap of -1 GB
- **THEN** the field shows an error and the saved settings are unchanged

### Requirement: Corrupt settings recovery
An unreadable or unparseable settings file SHALL be preserved as a backup copy, defaults SHALL be used, and the user SHALL be told once.

#### Scenario: Corrupt settings fall back
- **WHEN** the settings file contains invalid syntax at start-up
- **THEN** the application starts with defaults, a backup of the bad file exists beside it and a notice is shown

### Requirement: Classifier settings take effect
Changing classifier thresholds SHALL re-classify already probed files from stored probe data on the next rescan without reading their contents again.

#### Scenario: Threshold change reclassifies
- **WHEN** the minimum side is lowered to 100 px and an unchanged source is rescanned
- **THEN** files between 100 and 200 px that were junk are re-classified and no file content is read for the reclassification

### Requirement: Settings window
The application SHALL provide a settings window with sections (General, Appearance, Scanning, AI, Export) and a search field that filters settings by name. General SHALL include an Updates group showing the installed version, the update mode, the installation kind and whether it can update itself, the last check and its result, "Check for updates" and, when a previous version is kept, "Go back to <version>".

#### Scenario: Search filters settings
- **WHEN** the user types "cache" in the settings search
- **THEN** only settings whose name contains "cache" are shown

#### Scenario: Updates group shows the update state
- **WHEN** the settings window opens on a per-user installation with mode automatic, a completed check and a kept previous version
- **THEN** the Updates group shows the installed version, "Automatic", the installation kind, the time and result of the last check, "Check for updates" and "Go back to <previous>"

### Requirement: Scanning settings reach every scanner
The app and the CLI SHALL build their scanner options from the same settings: classifier thresholds, extra cache
patterns, hidden files, the preview cache size and the poster-frame tool. A change SHALL apply to the next scan
started, never to a running one.

#### Scenario: App rescan uses changed thresholds
- **WHEN** the minimum side is lowered to 100 px in the app's settings and an unchanged source is rescanned from the app
- **THEN** files between 100 and 200 px that were junk are re-classified, as they are when the CLI rescans, and no file content is read for the reclassification

#### Scenario: Hidden files setting honoured
- **WHEN** `scanning.include_hidden` is off and a source contains a hidden folder of photos
- **THEN** the scan does not list that folder, and turning the setting on and rescanning adds its photos

### Requirement: Pause on battery
When `general.pause_on_battery` is on, a running scan, whether started from the app or from a foreground CLI
scan command, SHALL pause when the machine switches to battery power. The app SHALL offer to resume when mains
power returns; the CLI SHALL resume a run it paused for battery by itself once mains power returns, and SHALL
never resume a pause the user requested. A CLI scan started with `--ignore-battery` SHALL not pause for power.

#### Scenario: Scan pauses on battery
- **WHEN** a scan is running with the setting on and the power source changes to battery
- **THEN** the scan pauses within a few seconds and the dashboard says why

#### Scenario: CLI scan pauses on battery
- **WHEN** a CLI scan is running with the setting on and the power source changes to battery
- **THEN** the run is paused within a few seconds, no further files are read while it stays on battery, and the command keeps running

#### Scenario: CLI scan resumes on mains power
- **WHEN** a CLI scan paused for battery sees mains power return
- **THEN** the same run resumes by itself and completes with status completed

#### Scenario: CLI scan started on battery pauses at once
- **WHEN** a CLI scan is started with the setting on while the machine is already on battery
- **THEN** the run is paused as soon as it starts, with `--json` the first output line is a `power` line with event `paused_on_battery`, and the run resumes and completes once mains power returns

#### Scenario: CLI ignore battery flag
- **WHEN** a CLI scan is started with `--ignore-battery` while the setting is on and the machine is on battery
- **THEN** the scan never pauses and completes, and stderr says that battery power is being ignored

#### Scenario: CLI setting off does not pause
- **WHEN** a CLI scan runs with the setting off and the power source changes to battery
- **THEN** the scan never pauses and no power line is printed

#### Scenario: CLI user pause not auto resumed
- **WHEN** a CLI scan is paused with `scan pause` from another terminal while on battery and mains power then returns
- **THEN** the run stays paused until `scan resume` is requested

#### Scenario: CLI resume on battery overrides
- **WHEN** `scan resume` is requested from another terminal for a CLI scan paused for battery while still on battery
- **THEN** the run continues and is not paused again for power until mains power has returned and been lost again

### Requirement: Scan new sources right away
The setting `scanning.scan_new_sources` ("Scan new sources right away", on by default) SHALL decide whether adding a source starts its scan. When it is off, an added source SHALL show "Not scanned yet", no run SHALL start, and the Sources view SHALL offer to scan just that source. The setting SHALL persist and the CLI's `doctor` SHALL report it.

#### Scenario: New source not scanned when the setting is off
- **WHEN** the setting is off and the user adds a folder in the Sources view
- **THEN** no run is active, the row shows "Not scanned yet" and the primary action scans only that source

#### Scenario: Scan new sources setting persists
- **WHEN** the setting is read from an empty configuration directory, turned off, saved and read again
- **THEN** it is on at first, off after the restart, and `doctor --json` reports it off

### Requirement: Review settings
The settings SHALL have a `review` section with `stack_window_s` (whole seconds, 1-60, default 5) and `stack_similarity` (`strict`, `balanced` or `loose`, default `balanced`), shown on a Review page of the Settings window. A value out of range or unknown SHALL be reported as a field error and replaced by its default, without discarding the rest of the file.

#### Scenario: Review defaults
- **WHEN** the settings are read from an empty configuration directory
- **THEN** the stack window is 5 s, the similarity is balanced, and `doctor --json` reports both

#### Scenario: Invalid stack window
- **WHEN** the settings file sets `stack_window_s = 0`
- **THEN** loading reports a field error for `review.stack_window_s`, uses 5, and keeps every other setting from the file

### Requirement: Update settings
Settings SHALL store the update mode (undecided, automatic, notify or off), shared by the application and the CLI. Upgrading a settings file from a version without it SHALL leave it undecided. An unknown mode SHALL be rejected by validation. The state the updater keeps (last check, the newest accepted version, ready and kept versions) SHALL be stored outside the settings file.

#### Scenario: Update mode persists and is shared
- **WHEN** the user sets the update mode to notify and restarts the application
- **THEN** the mode is notify and the CLI's update status reports notify

#### Scenario: Older settings file upgraded to undecided
- **WHEN** a version-3 settings file is loaded
- **THEN** the update mode is undecided, every other value is unchanged, and the saved file is version 4

#### Scenario: Unknown update mode rejected
- **WHEN** the settings file sets the update mode to `always`
- **THEN** validation reports the update mode key and the mode used is undecided

### Requirement: Update channel setting
Settings SHALL store the update channel, `stable` or `beta`, shared by the application and the CLI. It SHALL be `stable` by default and for a settings file without the key. An unknown channel SHALL be rejected by validation and behave as stable. Changing the channel SHALL NOT change the update mode, and SHALL NOT cause a check when the mode is undecided or off.

#### Scenario: Channel defaults to stable
- **WHEN** settings are read from an empty configuration directory, and from a settings file written before the channel existed
- **THEN** the channel is stable in both, and every other value of the older file is unchanged

#### Scenario: Channel persists and is shared
- **WHEN** the user sets the channel to beta and restarts the application
- **THEN** the channel is beta, the update mode is what it was, and the CLI's update status reports beta

#### Scenario: Unknown channel rejected
- **WHEN** the settings file sets the update channel to `nightly`
- **THEN** validation reports the update channel key and the channel used is stable

### Requirement: Update channel choice
The Updates group of the settings window SHALL show the channel with a choice between "Stable" and "Beta". Choosing Beta SHALL first say that beta versions arrive early, may have faults, and may upgrade the catalog so that going back is not possible, and SHALL take effect only when the user confirms.

#### Scenario: Beta needs confirmation
- **WHEN** the user chooses "Beta" in the Updates group and cancels the confirmation, then chooses it again and confirms
- **THEN** the channel is stable after the cancel and beta after the confirmation, and no update request is made by either while the update mode is off

### Requirement: Telemetry settings
Settings SHALL store the health-report choice (undecided, on or off) and the crash-report choice (off, ask or always). A new settings file SHALL have them undecided and off. Upgrading a settings file from a version without them SHALL leave them undecided and off and change no other value. An unknown value SHALL be reported by validation and behave as off. Report queues and the sent log SHALL be stored outside the settings file.

#### Scenario: Defaults are undecided and off
- **WHEN** settings are read from an empty configuration directory
- **THEN** health reports are undecided and crash reports are off

#### Scenario: Older settings file upgraded without opting in
- **WHEN** a version-4 settings file with update mode automatic is loaded
- **THEN** health reports are undecided, crash reports are off, every other value is unchanged, and the saved file is version 5

#### Scenario: Unknown telemetry value behaves as off
- **WHEN** the settings file sets health reports to `yes`
- **THEN** validation reports the health-report key, and nothing is recorded or sent

#### Scenario: Choice persists across restart
- **WHEN** the user turns health reports on and restarts the application
- **THEN** health reports are on and the card is not shown

### Requirement: Privacy group in the settings window
The General section of the settings window SHALL include a Privacy group, separate from the Updates group. It SHALL show a "Share anonymous health reports" switch, a one-line summary of what is sent, when the last report was sent or "Nothing has been sent", "See exactly what is sent", and a separate crash-report choice. The settings search SHALL find it under "privacy", "telemetry" and "reports".

#### Scenario: Privacy group shows the state
- **WHEN** the settings window opens with health reports off and no report ever sent
- **THEN** the Privacy group shows the switch off, "Nothing has been sent", "See exactly what is sent" and crash reports "Off"

#### Scenario: Reports cannot be sent yet
- **WHEN** the settings window opens in a build whose telemetry address is unset, with health reports on
- **THEN** the Privacy group says reports cannot be sent yet in this version

#### Scenario: Search finds the privacy settings
- **WHEN** the user types "telemetry" in the settings search
- **THEN** the health-report switch and the crash-report choice are shown
