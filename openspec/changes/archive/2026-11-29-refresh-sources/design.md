# Design

## Context

- `Scanner::refresh_sources` re-checks each root (`online`: the root is a folder and the volume UUID is the recorded
  one) and records the status. `CatalogBackend::sources()` calls it, so any `ScanMonitor::refresh_sources` re-checks.
- Starting a scan already re-checks the chosen sources (`spawn` calls `online` and records a status change), so a
  reconnected source can be scanned without a restart once the list lets the user pick it.
- The `Library` keeps a source cache (online or offline per source) that is cleared only by `activity()` during a
  scan and after an add.
- The Sources view refreshed only when created, after add, re-link or remove, and on scan events.

## Goals / Non-Goals

**Goals:** a reconnected source is usable without restarting; never block the UI thread; never pile up hung checks;
no polling while idle.
**Non-Goals:** a timer, OS mount or device events (platform specific, a new dependency), auto-scanning a source that
came back, changing the volume identity rule.

## Decisions

### D1. Triggers: a button, a command, and window activation while a source is offline
`ScanMonitor::recheck_sources(cx, why)` is the one entry. The Refresh button and the palette command call it
(`Why::Asked`). The shell observes window activation (`cx.observe_window_activation`) and calls it with
`Why::Focus` when the window becomes active.
- A `Focus` recheck is skipped when every source is online (known from the loaded rows) and when the last check
  started less than 10 s ago. Unknown rows (not loaded yet) skip too: the first load checks anyway.
- An `Asked` recheck always runs (it ignores the 10 s rule) unless one is in flight.
- No timer, so an idle app does nothing (app-shell "Quiet start", ADR-0029). A check costs one stat per root.

### D2a. Start limit, scans in progress, panics
- Starting a scan uses `ScanOptions::scan_start_check_timeout` (30 s; the start is off the UI thread); Refresh and
  the focus re-check keep 5 s.
- `online_all` answers `Some(up)` or `None` (no answer in time). A refresh during a running scan keeps the stored
  status on `None`; only `Some(false)` downgrades. Without a scan, `None` is offline.
- A guard owns each check's slot: on an answer or a panic it removes the map entry, sets offline when nothing was
  answered, and wakes the waiters. Checks are keyed by (root, recorded volume UUID).

### D2. Engine: each root on its own thread with a limit; a hung root is not asked twice
A stat of an unreachable network mount can block for minutes and cannot be cancelled. `Scanner::online` runs the
check (`metadata` is a folder, then the volume UUID) on a short-lived thread per root and waits at most
`ScanOptions::online_check_timeout` (default 5 s) on a channel. The roots of one refresh run in parallel, so a
refresh takes at most the limit, however many roots hang. A timeout means offline, which is also what a drive that
cannot answer is for the user.
- The scanner keeps the checks in flight, by root, each with its answer and a wake-up. A caller finding a check
  of its root already running (a stuck mount, or another refresh a moment older) joins it and waits against its own
  deadline; no second thread is started, so repeated refreshes of a hung mount leave one stuck thread, not many, and
  overlapping refreshes never read each other's check as an unreachable root. When the thread returns, the root
  leaves the map and the next refresh sees its real state.
- `online` is also used when a scan starts; it gets the same bound (a start on a hung mount no longer stalls).
- Alternative: poll in the UI with a timer. Rejected: ADR-0029 and the battery; the user's moments of interest (plug
  in, come back to the window) are the triggers we can see.
- Alternative: abandon `std::fs` for async I/O. Rejected: no portable cancellable stat exists.

### D3. Coalescing in the monitor
`ScanMonitor` keeps `rechecking: bool`. A request while it is set returns at once (the running one will deliver the
newest state; a drive plugged a moment after the check began is picked up by the next focus or Refresh). It is set
before the background task starts and cleared when the result is applied. The existing `refresh_sources` (after an
add or remove, where the answer must be fresh) is unchanged.

### D4. What a result updates
`CatalogBackend::sources()` already re-checks; it now also clears the Library's source cache (`Library::refresh_sources`),
so tile and inspector marks read the new status on the next query. When any source's online flag changed, the monitor
reloads the Library view (`refresh_after_decision`) so offline marks on visible tiles update, and records a line
"“Name” is back online" (or "“A”, “B” are back online") in `refresh_note`, shown under the Sources title until the
next check. A source that went offline gets no line. The status bar shows the source count only (it has no online
count); the "N sources · M online" title is the Sources list's.

### D5. Busy state
`rechecking` is observable: the button reads "Refreshing…" and is disabled while it is true (no spinner animation, so
an idle window stays idle).

## Risks

- A hung root leaves one parked thread until the mount answers. Bounded by one per root.
- Focus changes while a scan runs trigger a check; `sources()` already runs every few seconds during a scan's end
  events, and the check is a stat per root, so the cost is negligible.
