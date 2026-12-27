CREATE TABLE connections(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, connector TEXT NOT NULL, label TEXT NOT NULL, method TEXT NOT NULL,
  state TEXT NOT NULL, account TEXT, scopes TEXT NOT NULL, config TEXT NOT NULL, cursor TEXT,
  expires_at INTEGER, last_used_at INTEGER, last_ok_at INTEGER, last_check_at INTEGER, problem TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX connections_ws ON connections(workspace_id, connector, state);

CREATE TABLE mcp_servers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, title TEXT NOT NULL, transport TEXT NOT NULL,
  state TEXT NOT NULL, tools TEXT NOT NULL, effects TEXT NOT NULL, last_error TEXT, origin TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX mcp_servers_ws ON mcp_servers(workspace_id, name);
