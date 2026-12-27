-- Names and grants at the time of a change. Never store a pairing code, token or network address.
CREATE TABLE device_access_history(
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  at INTEGER NOT NULL, kind TEXT NOT NULL, device TEXT NOT NULL, changed_by TEXT,
  prior TEXT, granted TEXT
) STRICT;
