# Proposal

## Why

A rescan lists every folder of a source and compares the listing with the catalog; a catalogued file the listing
does not have is marked missing (ADR-0007). The walk records a folder it could not list, or an entry it could not
stat, and goes on, but the comparison never learns of it: every catalogued file under a folder that merely could not
be read this time (a permission change, a flaky cable, a share that hiccuped) is marked missing. Missing files leave
their duplicate groups, so keepers move and an export planned afterwards copies other files. The files were never
gone.

Two more failures were only written to the log: when the comparison itself failed (a catalog read error) the source
was skipped and the run still read as complete, and when writing the results failed at the end the run was recorded
as complete all the same.

## What Changes

- The walk reports what it could not read: the folders it could not list and the entries it could not stat.
- The comparison keeps every catalogued file at or under such a path as it is: not marked missing, not offered as
  the origin of a move, counted as "not read" in the diff. Files missing from folders that were read are marked
  missing as before.
- The run summary names the folders and entries not read, per source (the first 50, with the total); the scan
  summary of the CLI prints them and `--json` carries them; the dashboard's run summary says how many and that
  their photos were left as they are.
- A later scan that reads the folder marks what is really gone.
- A comparison that fails, a catalog write that is refused and a flush that fails mark the affected sources
  incomplete and are named in the summary (`problems`), so the run can be resumed and no fingerprint is recorded
  from a half-written state.

## Out of scope

- Retrying an unreadable folder within the run, or asking for permissions.
- A walk that loses its root: already handled (the source goes offline, nothing is diffed).
- Errors of single files while they are read: already per-file failures with retries (ADR-0008).
- Any catalog format change. The summary is the run's stats JSON, whose new fields default when absent.

## Impact

Capabilities: `incremental-rescan`, `scan-progress`. Crates: `ps-model` (one diff counter), `ps-scan` (walk, diff,
pipeline, summary), `ps-service` (run overview), `photosquirrel-cli` (scan summary), `ui-workspace` (run summary
notice). Depends on ADR-0004 (read-only sources), ADR-0007 (the rescan diff), ADR-0008 (resume, incomplete sources
as a field of the summary), ADR-0019 (sampled progress, no per-file events), ADR-0027 (CLI). No new architectural
decision: the diff rule of ADR-0007 is applied only to what was actually listed. The corpus gate is unaffected
(a corpus scan has no unreadable folder) and `rescan-nochange-100k` pays one empty-set check.
