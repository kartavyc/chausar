-- One row per file Chausar knows about. The file itself lives on disk; every version's bytes live in
-- the content-addressed blob store under the engine home.
CREATE TABLE files(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, path TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL,
  mime TEXT NOT NULL, size INTEGER NOT NULL, sha256 TEXT NOT NULL, version INTEGER NOT NULL, state TEXT NOT NULL,
  by TEXT NOT NULL, mtime INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, trashed_at INTEGER
) STRICT;
CREATE UNIQUE INDEX files_live ON files(workspace_id, key) WHERE state='live';
CREATE INDEX files_ws ON files(workspace_id, state);

CREATE TABLE file_versions(
  file_id TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE, version INTEGER NOT NULL, sha256 TEXT NOT NULL,
  size INTEGER NOT NULL, path TEXT NOT NULL, by TEXT NOT NULL, note TEXT, at INTEGER NOT NULL, PRIMARY KEY(file_id, version)
) STRICT;
CREATE INDEX file_versions_sha ON file_versions(sha256);

-- Folders the owner chose to share with Chausar, shown under `Linked/<name>`.
CREATE TABLE file_links(
  workspace_id TEXT NOT NULL, name TEXT NOT NULL, disk_path TEXT NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY(workspace_id, name)
) STRICT;

CREATE TABLE file_snapshots(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, label TEXT NOT NULL, path TEXT NOT NULL, entries TEXT NOT NULL,
  files INTEGER NOT NULL, bytes INTEGER NOT NULL, by TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE file_quotas(workspace_id TEXT PRIMARY KEY, bytes INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;

CREATE VIRTUAL TABLE files_fts USING fts5(file_id UNINDEXED, workspace_id UNINDEXED, path, body, tokenize='unicode61 remove_diacritics 2');

CREATE TABLE terminals(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, command TEXT NOT NULL,
  cwd TEXT NOT NULL, state TEXT NOT NULL, exit_code INTEGER, pid INTEGER, by TEXT NOT NULL, log_path TEXT NOT NULL,
  cols INTEGER NOT NULL, rows INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX terminals_ws ON terminals(workspace_id, state);
