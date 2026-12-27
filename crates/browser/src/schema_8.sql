-- This computer's owner-managed profiles and exact-origin excerpt assignments.
CREATE TABLE browser_supervised_profiles(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  name TEXT NOT NULL, created_at INTEGER NOT NULL,
  UNIQUE(workspace_id, id)
) STRICT;
CREATE TABLE browser_supervised_assignments(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, profile_id TEXT NOT NULL,
  origin TEXT NOT NULL, agent_id TEXT NOT NULL,
  UNIQUE(profile_id, origin, agent_id),
  FOREIGN KEY(workspace_id, profile_id) REFERENCES browser_supervised_profiles(workspace_id, id) ON DELETE CASCADE
) STRICT;
