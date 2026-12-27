CREATE TABLE agent_call_preferences (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE agent_calls (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL UNIQUE REFERENCES runs(id) ON DELETE CASCADE,
    state TEXT NOT NULL,
    reason TEXT NOT NULL,
    approved INTEGER NOT NULL CHECK (approved IN (0, 1)),
    answered_by TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX agent_calls_ringing ON agent_calls(state) WHERE state='ringing';
CREATE INDEX agent_calls_recent ON agent_calls(created_at DESC);
