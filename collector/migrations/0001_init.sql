-- Counters only. No address, header, timestamp or body is ever stored (docs/telemetry.md, "What the collector keeps").
-- Absent optional values are the empty string so they can be part of the primary key.

-- One row per combination of documented values per UTC day; n counts the events.
-- a, b, c hold the event's own closed values; the mapping per event name is in src/index.ts.
CREATE TABLE counts (
  day             TEXT NOT NULL,
  name            TEXT NOT NULL,
  app             TEXT NOT NULL,
  os_family       TEXT NOT NULL,
  os_distribution TEXT NOT NULL,
  os_version      TEXT NOT NULL,
  arch            TEXT NOT NULL,
  kind            TEXT NOT NULL,
  a               TEXT NOT NULL,
  b               TEXT NOT NULL,
  c               TEXT NOT NULL,
  n               INTEGER NOT NULL,
  PRIMARY KEY (day, name, app, os_family, os_distribution, os_version, arch, kind, a, b, c)
) WITHOUT ROWID;

-- One row per crash fingerprint (hash of app, location and the first 5 frames); one copy of the stack JSON.
CREATE TABLE crashes (
  fingerprint TEXT NOT NULL PRIMARY KEY,
  app         TEXT NOT NULL,
  os_family   TEXT NOT NULL,
  arch        TEXT NOT NULL,
  kind        TEXT NOT NULL,
  thread      TEXT NOT NULL,
  location    TEXT NOT NULL,
  stack       TEXT NOT NULL,
  n           INTEGER NOT NULL
) WITHOUT ROWID;
