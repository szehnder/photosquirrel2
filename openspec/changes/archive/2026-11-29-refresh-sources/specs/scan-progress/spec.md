## ADDED Requirements

### Requirement: Refresh the sources on request
The Sources view SHALL have a Refresh button, and the command palette SHALL offer "Refresh sources". Either SHALL re-check every source's root in the background, update the list, the online count and the Library's online marks, and name a source that came back online. While it runs the button SHALL show a busy state, and a second request SHALL be dropped. It SHALL NOT start a scan.

#### Scenario: Refresh button rechecks the sources
- **WHEN** a source is offline, its root comes back and Refresh is clicked
- **THEN** the button shows Refreshing until the check ends, then the source shows online and the title counts it

#### Scenario: Refresh names the source that came back
- **WHEN** a refresh finds an offline source online
- **THEN** a line under the title says the source is back online, and it is gone at the next check

#### Scenario: Refresh while checking is coalesced
- **WHEN** Refresh is requested while a check is running
- **THEN** no second check starts

#### Scenario: Source back online is not scanned by itself
- **WHEN** a never-scanned source comes back online through a refresh
- **THEN** no run starts, and the primary action offers to scan it

#### Scenario: Library marks follow a recheck
- **WHEN** a source's root disappears and comes back and the sources are re-checked
- **THEN** the Library's items of that source read offline, then online
