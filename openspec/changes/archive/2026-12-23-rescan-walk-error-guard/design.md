# Design

## Context

- `walk` returns the regular files it listed plus `errors` (path and message) for a non-root folder that could not
  be listed and for an entry whose stat failed. A root that cannot be listed ends the walk and the source goes
  offline; nothing is diffed.
- `diff` merge-joins the listed files with the catalog rows (ADR-0007). A row without a listed file is missing: it
  is counted, marked with `MarkMissing` when it was present, and offered as the origin of a move by content.
- `walk_and_diff` logged a failed diff and returned nothing for the source, which the pipeline treats as "nothing
  to do". `finish` logged a failed flush before and after recording the run.
- A source the run could not finish is `incomplete` in the summary (ADR-0008): the run is resumable and
  `record_measures` skips it.

## Goals / Non-Goals

**Goals:** a folder that was not read changes nothing below it; the user is told which; truly missing files are
still found; a run whose results may not have reached the catalog never reads as complete.
**Non-Goals:** see the proposal's Out of scope.

## Decisions

### D1. The walk returns the paths it could not read
`WalkOutput::unread`: the relative path of every folder that could not be listed and of every entry that could not
be stat-ed (it may be a folder: everything under it is unknown). `errors` stays as it is (messages for the
dashboard's error list).

### D2. The diff protects rows at or under an unread path
`diff` takes the unread paths as a set. A catalog row with no listed file, not in the quarantine folder, whose path
or one of its ancestors is in the set:
- is not counted `missing` and not marked missing; it is counted in the new `DiffCounts::unread`;
- counts as present with its stored stage, so the stage totals still equal the catalog's;
- is not a move candidate: a copy of it found elsewhere is a new file, not that file moved.
A row that was already missing before stays missing and stays a move candidate (nothing changes for it).
The check is one hash lookup per ancestor, only for rows without a listed file, and is skipped when the set is
empty, so an ordinary rescan pays nothing (ADR-0007's budget).

### D3. The summary names what was not read
`SourceSummary::unread` holds the first 50 unread paths in walk order; `walk_errors` (existing) is their total.
The CLI's scan summary prints them under the source and they are in `--json` because the summary is. The run
overview carries the total and the names; the dashboard's run summary shows one notice ("3 folders could not be
read. Their photos were left as they are; scan again once they can be read."). No per-file events (ADR-0019).

### D4. Failures that used to be log lines make the source incomplete
`RunCtx::problem(sources, text)` records a line in the run's `problems` and marks the sources incomplete:
- a failed diff: that source (nothing of it is processed, nothing marked missing);
- a refused catalog write (`submit`): every source of the run (the writer is shared);
- a failed flush before the summary: every source; the stored summary lists them;
- a failed final flush (the summary itself may not be stored): the returned summary and the progress snapshot list
  every source incomplete.
The run status stays `completed` or `cancelled`; incompleteness is the summary's field (ADR-0008), which is what
resume, "never scanned" and the fingerprint measure already read.

### D5. Fault injection for tests
The instrumented file layer gains `deny_list(path)` (listing the folder fails) and `deny_entry(path)` (the entry's
stat fails), so the scenarios run on every platform without `chmod`. `ScanOptions::faults` (a test hook like
`read_delay`) can fail the next diff or the next flushes.

## Risks / Trade-offs

- A folder that is unreadable for good keeps its rows present forever; the summary says so at every scan, and
  removing the folder from disk (the parent then lists without it) marks them missing.
- A file deleted from a folder that also could not be read is found missing one scan later. Late is safe.

## Verification

```
cargo test -p ps-scan --lib walk
cargo test -p ps-scan --test walk_guard
cargo test -p photosquirrel-cli --test cli folders_not_read
cargo test -p ui-workspace --test scan_dashboard folders_were_not_read
cargo xtask ci
openspec validate rescan-walk-error-guard --strict
photosquirrel-cli eval-corpus   # corpus gate unchanged
```
