## ADDED Requirements

### Requirement: Offline sources are re-checked when the window is activated
When the window becomes active and at least one source is offline, the shell SHALL re-check the sources in the background, at most once every 10 seconds. It SHALL do nothing when every source is online or when the window is deactivated, and SHALL NOT re-check on a timer. The command palette SHALL list "Refresh sources".

#### Scenario: Focus rechecks offline sources
- **WHEN** a source is offline, its root comes back and the window is activated
- **THEN** the sources are re-checked and the source shows online

#### Scenario: Focus skips when every source is online
- **WHEN** every source is online and the window is activated
- **THEN** no check is made

#### Scenario: Focus recheck is debounced
- **WHEN** the window is activated twice within 10 seconds while a source stays offline
- **THEN** one check is made, and a third activation after 10 seconds makes another

#### Scenario: Refresh sources command in the palette
- **WHEN** the command palette is searched for "refresh sources"
- **THEN** it lists the command, and running it re-checks the sources
