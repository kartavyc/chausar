-- Each owner authorization has a fresh identity, even after re-enabling the same URL.
-- Only the vault knows the destination and signing key.
CREATE TABLE mcp_callbacks (
  id TEXT PRIMARY KEY,
  key_id TEXT NOT NULL UNIQUE REFERENCES model_client_keys(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE
) STRICT;
