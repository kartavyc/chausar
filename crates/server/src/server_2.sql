-- Workspace files made here or received here (`transfer`), by id. Their bytes are under
-- <home>/transfers/<id>.chausar; a download link is a one-time capability kept only as a hash.
CREATE TABLE transfer_files(
  id TEXT PRIMARY KEY, direction TEXT NOT NULL, workspace_id TEXT, name TEXT NOT NULL, size INTEGER NOT NULL,
  done INTEGER NOT NULL, token_hash TEXT UNIQUE, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL
) STRICT;
-- A move between the owner's own engines: the receiving engine names the one file it expects.
CREATE TABLE transfer_tickets(hash TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, expires_at INTEGER NOT NULL) STRICT;
-- Values a power had before it arrived switched off, so the owner can switch it back on.
CREATE TABLE transfer_arrived(
  workspace_id TEXT NOT NULL, tbl TEXT NOT NULL, row_key TEXT NOT NULL, col TEXT NOT NULL, value TEXT,
  PRIMARY KEY(workspace_id, tbl, row_key, col)
) STRICT;
-- Moves of a workspace to another engine, one step at a time so a broken one goes on from where it was.
CREATE TABLE moves(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, server_id TEXT NOT NULL, state TEXT NOT NULL,
  file_id TEXT, upload_id TEXT, sent INTEGER NOT NULL DEFAULT 0, keep TEXT NOT NULL, seen TEXT,
  counts TEXT, error TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
