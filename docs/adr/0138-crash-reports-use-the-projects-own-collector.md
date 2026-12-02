# 0138. Crash reports go to the project's own collector in a fixed format, and symbols are kept outside the packages

- Status: accepted
- Date: 2026-12-01
- Deciders: maintainers

The owner asked for the `update-telemetry` change to be built, including stage 2, and for this record to be accepted
with it. **The owner may overturn it**; nothing else in the change depends on the choice of backend.

## Context
Stage 2 of ADR-0130 sends opt-in crash reports (Rust panics only). The choice is a backend and where symbol files
live. Requirements: the most privacy-preserving option, free tier, no vendor lock for shipped clients.

## Decision
- **Own format, same collector as health reports** (`POST /v1/crash` on the telemetry hostname). The report holds:
  version, system fields, a fixed thread role, the panic's source location rewritten to a path inside the build tree
  (anything else is left out) and up to 64 stack frames. A frame inside PhotoSquirrel's own binary is written as a
  signed offset from one fixed anchor function (`ps_telemetry::crash::anchor`), so no platform-specific module code is needed;
  frames elsewhere are written as `other` with no address. Never the panic message, memory, log lines or an identifier.
- The collector stores counts per fingerprint (a hash of version, location and the top frames) and one copy of the
  stack. No IP address, no arrival time.
- **Symbols stay out of the packages and are kept per version and platform** by `cargo xtask symbols`, which builds
  the `dist-symbols` profile (the `dist` settings with line tables and no stripping) and keeps its debug information
  in `target/symbols/<version>/<platform>/`. The owner stores them with the release records (public release
  assets are possible: the source is public too). `cargo xtask symbolicate` resolves a report on the owner's machine
  with `addr2line` and `nm`. Packaged binaries are built exactly as before.

## Alternatives considered
- **Sentry (hosted)** - free Developer plan (5,000 errors, 1 user, 30 days; verified 2026-12-01), but the SDK's defaults
  collect device context, and the project would receive data it chose not to define. Possible later as a backend
  behind the collector.
- **GlitchTip, Bugsink (Sentry-compatible, self-hosted)** - own server to run; hosted GlitchTip free is 1,000
  events/month. Not free of upkeep.
- **Minidumps** - hold memory (file names, EXIF text, pixels). Ruled out by ADR-0130.
- **Linking a vendor SDK** - the SDK decides what is sent and ties shipped clients to the vendor.

## Consequences
- Offsets are only meaningful with the symbol file of the same version and platform. The symbols build must
  reproduce the packaged code (same commit, same flags except debug info and stripping); the release round trip must
  check one known panic location resolves.
- Segmentation faults in C decoders, out-of-memory kills and hangs are not seen.

## Revisit when
Native crashes matter more than panics, or the report volume outgrows the collector's free tier.
