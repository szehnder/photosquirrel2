# Proposal

## Why

A source on a network drive or a USB-C drive shows as offline when the app starts while the drive is away. The owner
reconnects the drive and the source stays offline: the engine can re-check a root, but the app asks it only when the
Sources view is created, after an add, re-link or remove, and on some scan events. There is no way to ask again, and
nothing asks when the user comes back to the window. Only a restart fixed it.

## What Changes

- **Refresh** button in the Sources header (next to Add source) and a command "Refresh sources" re-check every
  source's root in the background and update the list, the "N sources · M online" title, the Library's online and
  offline marks and the open Library view. A source that came back is named in a line under the title.
- **On window focus**: when the window becomes active and at least one source is offline, the same check runs in the
  background, at most once every 10 s. All sources online means no work. There is no timer.
- **Bounded and coalesced**: each root is checked on its own thread with a 5 s limit (a hung network mount counts as
  offline); a root whose check is still hung is not checked again; a request while a refresh runs is dropped.
- The volume rule is unchanged: an empty mount point left behind by an unplugged drive is not the drive.
- Nothing starts a scan by itself. A source that came back is offered a scan only by the existing rules.
- CLI: `sources` re-checks on every call; a scenario proves it. Fix found on the way: it failed with "the catalog is open read-only" whenever a status had to change, because the CLI opens the catalog as an observer; it now reports the fresh status without storing it.
- ADR-0136 records the rule (request and focus, never a timer; bounded).

## Impact

Capabilities: `sources`, `scan-progress`, `app-shell`, `cli`. Crates: `ps-scan`, `ps-service` (untouched API),
`ui-workspace`. No catalog change, no file read or written; the scanner stays read-only. The corpus gate is unaffected
(grouping is not touched).
