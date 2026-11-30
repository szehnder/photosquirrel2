# 0136. Offline sources are re-checked on request and on window focus, never on a timer; a root check is bounded

- Status: accepted
- Date: 2026-11-29
- Deciders: maintainers

## Context
A source whose drive was away at start-up shows offline (ADR-0006). The owner reconnected the drive and the source
stayed offline until a restart, because the app re-checked roots only when the Sources view was created, after an
add, re-link or remove, and on some scan events. A stat of an unreachable network mount can block for minutes and
cannot be cancelled, so a naive re-check on the UI thread, or one started again for every request, would freeze or
pile up threads. The app must stay idle when nothing happens (ADR-0029).

## Decision
- A re-check of every source's root runs (1) when the user asks (a Refresh button on the Sources view and the
  command "Refresh sources"), and (2) when the window becomes active while at least one source is offline, at most
  once every 10 seconds. It never runs on a timer, and not when every source is online.
- It always runs on a background thread; one is in flight at a time and a request meanwhile is dropped.
- Each root is checked on its own short-lived thread and waited for at most 5 seconds (`ScanOptions::online_check_timeout`).
  No answer means offline. A root whose check is still running (stuck, or another refresh's) is joined, never checked again.
- The rule for "online" is unchanged: the root is a folder and its volume UUID is the recorded one.
- A source that came back is never scanned by itself.

## Alternatives considered
- **A timer** — wakes an idle app and drains batteries for a rare event.
- **OS mount or device notifications** — platform specific code and dependencies for a patch-sized problem; focus
  covers "plug in, come back to the app".
- **Wait unbounded on a background thread** — the Refresh button would stay busy for as long as the mount hangs.

## Consequences
A reconnected drive is usable at the next focus or Refresh. One parked thread per hung root at most. Starting a scan
on a hung mount no longer stalls the start.

- Starting a scan waits up to 30 s (`ScanOptions::scan_start_check_timeout`, off the UI thread) for each root, so a
  sleeping HDD or a slow NAS is not recorded offline and skipped; Refresh and the focus re-check keep 5 s.
- While a scan is running a timeout alone never downgrades an online source (the scan itself keeps the disk busy);
  only a definite answer (not a folder, another volume, a panicked check) does. The stored status stands.
- A check thread that panics still ends its check: the root reads offline for it and the next check asks again.
- Checks in flight are keyed by root and recorded volume UUID, so a caller never takes an answer to a question
  about another drive.

## Revisit when
A cheap, portable mount-change notification exists, or the 5 second limit is too short for a real NAS wake-up.
