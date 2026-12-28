-- Only shared text can travel with a workspace. Private readers are grants on this engine.
CREATE TABLE task_scratchpads (
  workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
  text TEXT NOT NULL,
  revision TEXT NOT NULL
) STRICT;

CREATE TABLE task_private_scratchpads (
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  reader TEXT NOT NULL,
  text TEXT NOT NULL,
  revision TEXT NOT NULL,
  PRIMARY KEY (workspace_id, reader)
) STRICT;
