-- Only the live request. Ended sessions leave an audit trail in transitions
-- and computer_actions. The reviewed picture never enters SQLite.
CREATE TABLE computer_views(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, device_id TEXT NOT NULL,
  device_grant TEXT NOT NULL, turn INTEGER NOT NULL, state TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX computer_one_view ON computer_views((1));
