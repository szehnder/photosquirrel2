# What PhotoSquirrel can report about itself

**By default PhotoSquirrel sends nothing about you.** Two kinds of report exist, and both are **off until you turn
them on** in Settings > General > Privacy. Each is a separate choice. Neither contains your name, an ID of any kind,
a path, a file name, a locale, a time zone, or anything about your photos, sources or catalog.

Decision records: [ADR-0130](adr/0130-opt-in-anonymous-telemetry.md) (the rules),
[ADR-0137](adr/0137-ps-telemetry-crate.md) (the code), [ADR-0138](adr/0138-crash-reports-use-the-projects-own-collector.md)
(crash reports).

## What is sent, and when

- **Health reports** (`Share anonymous health reports`). Once a day at most, never in the first minute after the app
  starts, one small HTTPS `POST` with the fields below: the app's version, your operating system family and
  version, the CPU architecture, how PhotoSquirrel was installed, and whether updates worked. If you turn the switch
  on, only events from then on are queued; nothing about earlier days is sent.
- **Crash reports** (`Crash reports`: Off, Ask me each time, Always send). After PhotoSquirrel stopped on a Rust
  panic: the version, the same system fields, a thread role, the place in PhotoSquirrel's own source code where it
  stopped, and where in the program it was. **Never the panic message**, memory, log lines or paths. With *Ask me each
  time* the next start shows you the whole report first and sends it only if you say so.
- The update check itself is unchanged and carries nothing (see the README, "What a check sends").

Settings > General > Privacy > **See exactly what is sent** shows the exact text of the report waiting to be sent, the
last 10 reports sent, and, before you opt in, an example built from your own system. **Copy** puts it on the
clipboard. A report is sent exactly as shown.

Reports go to one fixed address built into the app. **In this version that address is not set yet**: reports cannot
be sent, nothing is queued, the switch in Settings is shown disabled and says so. When a version that has an address
ships, this page and the release notes name it. Your answer is saved together with the address it was given for: a
later version with a different address asks you again instead of treating the old answer as yours, and an "on" saved
by a version that had no address (it could not have been a real answer) is not carried over.

**Your IP address is not stored. Like any internet request, it is visible to the network and to the collector's host
while it travels.** The request carries a fixed small set of headers (listed in the test
`scenario_telemetry_request_carries_no_identifiers`): the product name as user agent, `Content-Type: application/json`,
`Content-Length`, `Host`, `Accept: */*` and `Accept-Encoding: gzip`, and nothing else: no cookie, no referrer and no
authorization.

## Switching it off

One click on the switch in Settings turns health reports off at once, deletes anything waiting, and sends nothing
(no "opted out" message either). The environment variables `PHOTOSQUIRREL_TELEMETRY=0` and `DO_NOT_TRACK=1` force
both kinds off for that run; Settings then says so. The command-line program, the update helper and developer
builds never send reports at all.

## The schema (version 1)

Every report is one JSON document. The block below is generated from the code by `ps-telemetry`, and a test fails
when it differs from this page.

```text
schema 1
health report: schema os arch kind events
os: family distribution? version?
event active_day: name day app update_mode
event update_check: name day app result reason?
event update_download: name day app target result reason?
event update_install: name day app previous target result reason?
crash report: schema app os arch kind thread location? stack
frame: module offset?
values family: linux macos windows
values distribution: ubuntu debian fedora arch manjaro linuxmint pop opensuse-leap opensuse-tumbleweed elementary rhel rocky almalinux centos nixos endeavouros zorin other
values arch: x86_64 aarch64
values kind: appimage mac_app windows_setup deb archive
values update_mode: undecided automatic notify off
values check_result: up_to_date available failed
values download_result: ok failed
values install_result: ok failed rolled_back
values reason: network http_status untrusted_redirect signature hash_mismatch no_space os_refused version_check start_failed user io other
values thread: main scan decode export update ai other
values module: photosquirrel other
limits: events 50, bytes 16384, frames 64
```

Field notes:

| Field | Meaning |
|---|---|
| `schema` | always `1` |
| `os.family`, `os.version` | operating system family and `major.minor` (macOS `15.1`, Ubuntu `24.04`; Windows `10` or `11`); `version` is left out when unknown or rolling |
| `os.distribution` | Linux only; one of a built-in list of common distributions, otherwise `other` (no version string from `os-release` is sent) |
| `arch`, `kind` | CPU architecture and installation kind |
| `day` | the UTC date the event was recorded (`2027-03-02`); never a time |
| `app`, `previous`, `target` | PhotoSquirrel versions (`0.5.1`, optionally `-rc.1`) |
| `update_mode` | the update choice, only inside `active_day` (at most one per UTC day) |
| `result`, `reason` | closed values above; `reason` only with `failed` or `rolled_back`, and is a class, never a message |
| `thread` | one of the app's own thread roles |
| `location` | the place the panic happened, rewritten to `crates/<crate>/src/<file>.rs:<line>:<column>`, `<crate>-<version>/src/...` or `rustc/library/...`; left out if it has any other shape |
| `stack[]` | at most 64 frames; `photosquirrel` frames carry an `offset`, hex, signed, from one fixed function in the program (resolved with the release's symbol file); any other frame is just `other` |

Example health report (what "See exactly what is sent" shows before you opt in, with your own system's values):

```json
{"schema":1,"os":{"family":"linux","distribution":"ubuntu","version":"24.04"},"arch":"x86_64","kind":"appimage","events":[{"name":"active_day","day":"2027-03-02","app":"0.5.1","update_mode":"automatic"},{"name":"update_check","day":"2027-03-02","app":"0.5.1","result":"available"},{"name":"update_download","day":"2027-03-02","app":"0.5.1","target":"0.5.2","result":"ok"}]}
```

Example crash report:

```json
{"schema":1,"app":"0.5.1","os":{"family":"macos","version":"15.1"},"arch":"aarch64","kind":"mac_app","thread":"scan","location":"crates/ps-scan/src/walk.rs:212:17","stack":[{"module":"photosquirrel","offset":"0x1a2b3c"},{"module":"photosquirrel","offset":"-0x40"},{"module":"other"}]}
```

## What is never in a report

Any identifier (user, device, installation, session or report), including a random one: reports cannot be linked to
each other. No locale or language, time zone, time of day, host or user name, path or file name, hardware model, GPU,
number of starts, how long the app ran, sizes, counts of photos, sources or duplicates, error text, log lines, the
update's download size, HTTP status numbers, the update channel, or anything the updater uses for gradual rollout.

## What the collector keeps

The collector is open source in this repository (`collector/`). It accepts a report only if it matches the schema
exactly (anything else is answered `400` and dropped). For health reports it stores **daily counts** per combination
of the documented values, nothing else. For crash reports it stores a count per fingerprint and one copy of the
stack. It does not read or store the sender's IP address or any request header, writes no log, sets no cookie and
keeps no arrival time. What is honest to say about IP addresses: any HTTPS request shows the sender's address to the
network operators in between, and to the hosting provider that carries the request (Cloudflare, once the collector
is deployed); the project never receives or stores it. A `410` answer from the collector tells the app to stop
sending until a newer version.

### What bounds the collector

The collector is public and its schema is published, so anyone can post invented reports. A secret in the app would
not help (it ships in the binary). What bounds the damage, all in `collector/src/index.ts` and checked by its tests:

- A body is accepted only if it matches the schema exactly, and at most 16 KiB; everything else is `400` and dropped.
- App, previous and target versions must be plausible: a final release of `collector/releases.json`, or a few patch
  versions above the highest one or the next minor, or a release candidate numbered 1 to 20 of those. So the number
  of distinct version values is a few dozen, not millions.
- A crash location must have one of the shapes the app rewrites to: a workspace path (`crates/...`, `xtask/...`), a
  registry crate (`name-1.2.3/...`) or the standard library (`rustc/library/...`). Nothing else is stored.
- Crash rows are capped (2000 fingerprints by default). A new fingerprint beyond the cap is answered `429` and not
  stored; a known one still counts. Health rows are bounded by the closed value sets and the plausible versions.
- A request writes at most 50 rows (identical events of one report are one write that adds their number), and a crash
  report writes at most two.

What this does not prevent: someone who posts many valid reports from many addresses can still use up the free
tier's daily row writes (100,000 on Cloudflare's free plan) and make the collector answer errors for the rest of
the day; the apps then drop or retry later and nothing else breaks. Counts can also be inflated by invented valid
reports, so they are an indication, not a census. The per-address rate-limiting rule on the host and the caps above
are the limits; a paid plan or a different host is the next step if it ever matters.

Downloads of releases are counted by GitHub and read by the project from GitHub's public data
(`cargo xtask release-stats`). That needs nothing from the app.
