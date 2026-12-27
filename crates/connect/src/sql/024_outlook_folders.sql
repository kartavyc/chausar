CREATE TABLE outlook_folder_sync(
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
  binding TEXT NOT NULL,
  folder_id TEXT NOT NULL,
  name TEXT NOT NULL,
  path TEXT NOT NULL,
  enrolled_at INTEGER NOT NULL,
  cursor TEXT,
  checked_at INTEGER,
  delayed INTEGER NOT NULL DEFAULT 0,
  UNIQUE(connection_id, binding, folder_id)
) STRICT;
