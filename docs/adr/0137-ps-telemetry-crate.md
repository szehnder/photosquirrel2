# 0137. A `ps-telemetry` I/O crate holds the report schema, the queue, the sender and the crash capture

- Status: accepted
- Date: 2026-12-01
- Deciders: maintainers

## Context
ADR-0130 lets the desktop app send fixed, anonymous reports after an opt-in. The code must be easy to audit: what can
be sent is one schema, and the sender is one small module. ADR-0127 gave the updater its own crate with a blocking
`ureq` client; the UI crates must stay free of HTTP clients (the "Quiet start" dependency check).

## Decision
- A new I/O crate `crates/ps-telemetry` (no gpui-kit, no tokio). It holds the closed schema types and their only
  serializer, the system-values probe, the queue, the sent log and state files, the sender (one `POST`, no
  redirects, no cookies), and the crash capture and symbolication.
- Dependencies: `serde`, `serde_json`, `ureq` (rustls, platform verifier; already linked), `thiserror`, `log`, and
  `backtrace` (already in the lock file through other crates) for stack addresses. No other new crate.
- It does not depend on `ps-update`: `ps-service` translates the updater's types into the crate's own closed enums,
  so the schema cannot grow because an updater type grew. `ps-service` exposes `TelemetryService` to the UI.
- `cargo xtask layering` forbids `ps-telemetry` to the core crates and to `ui-*`, and lists its file operations per
  module. `photosquirrel-cli` reaches it only through `ps-service` (which it already links), never names it, and
  never constructs a `TelemetryService`: layering checks that no CLI source mentions the crate or the service, and
  the service sends only when built as the release desktop app.
- `xtask` depends on `ps-telemetry` for `symbolicate` only.

## Alternatives considered
- **A module of `ps-update`** - the updater would then send data about the user's system.
- **Inside `ps-service`** - network code in the facade.
- **Making the CLI structurally free of the crate with a cargo feature** - features unify across a workspace
  build, so it would not hold; the source check and the release-only rule do.

## Consequences
- One crate to read for "what can leave the machine"; a schema test keeps `docs/telemetry.md` equal to it.
- The CLI binary contains the crate's code (through `ps-service`) but cannot reach it.

## Revisit when
A second consumer of reports appears, or `ps-service` is split so the CLI can drop the dependency.
