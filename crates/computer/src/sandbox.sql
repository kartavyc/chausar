CREATE TABLE computer_sandboxes(
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('queued','starting','active','closing','closed')),
  approval_id TEXT UNIQUE,
  image TEXT NOT NULL,
  runtime_store TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  start_error TEXT,
  cleanup_error TEXT,
  cleanup_after INTEGER
) STRICT;
CREATE INDEX computer_sandboxes_workspace ON computer_sandboxes(workspace_id, state, created_at);
