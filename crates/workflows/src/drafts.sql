-- A workflow being written from a description. `draft` is the latest attempt that could be read.
CREATE TABLE workflow_drafts(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, workflow_id TEXT REFERENCES workflows(id) ON DELETE CASCADE, state TEXT NOT NULL,
  prompt TEXT NOT NULL, agent_id TEXT, base TEXT, run_id TEXT, draft TEXT, round INTEGER NOT NULL, doing TEXT, error TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX workflow_drafts_ws ON workflow_drafts(workspace_id, created_at);
