-- A counter that bounds the number of crash rows (src/index.ts, CRASH_ROW_LIMIT). It holds a number only.
CREATE TABLE limits (
  name TEXT NOT NULL PRIMARY KEY,
  n    INTEGER NOT NULL
) WITHOUT ROWID;
INSERT INTO limits (name, n) VALUES ('crash_rows', 0);
