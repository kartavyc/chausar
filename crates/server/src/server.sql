CREATE TABLE devices(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL, platform TEXT, token_hash TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL, last_seen_at INTEGER, last_ip TEXT, revoked_at INTEGER, push TEXT
) STRICT;
CREATE TABLE pairings(
  id TEXT PRIMARY KEY, code_hash TEXT NOT NULL UNIQUE, name TEXT, role TEXT NOT NULL, expires_at INTEGER NOT NULL,
  used_at INTEGER, device_id TEXT, created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE servers(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, url TEXT NOT NULL, version TEXT, added_at INTEGER NOT NULL,
  last_ok_at INTEGER, last_error TEXT
) STRICT;
CREATE TABLE transfers(
  bundle_id TEXT NOT NULL, direction TEXT NOT NULL, workspace_id TEXT NOT NULL, source TEXT NOT NULL,
  counts TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(bundle_id, direction)
) STRICT;
CREATE TABLE soak_runs(job_id TEXT PRIMARY KEY, done INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
