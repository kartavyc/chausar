CREATE TABLE dashboards(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, title TEXT NOT NULL, doc TEXT NOT NULL, version INTEGER NOT NULL,
  -- `owner` once the owner takes over: agents can then only propose, not save.
  held_by TEXT, schedule TEXT, next_snapshot_at INTEGER, archived_at INTEGER,
  created_by TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX dashboards_ws ON dashboards(workspace_id, updated_at);

CREATE TABLE dashboard_versions(
  dashboard_id TEXT NOT NULL, version INTEGER NOT NULL, doc TEXT NOT NULL, actor TEXT NOT NULL, note TEXT, at INTEGER NOT NULL,
  PRIMARY KEY(dashboard_id, version)
) STRICT;

CREATE TABLE dashboard_snapshots(
  id TEXT PRIMARY KEY, dashboard_id TEXT NOT NULL, workspace_id TEXT NOT NULL, version INTEGER NOT NULL,
  data TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX dashboard_snapshots_by ON dashboard_snapshots(dashboard_id, at);

CREATE TABLE dashboard_comments(
  id TEXT PRIMARY KEY, dashboard_id TEXT NOT NULL, workspace_id TEXT NOT NULL, widget_id TEXT, text TEXT NOT NULL,
  actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX dashboard_comments_by ON dashboard_comments(dashboard_id, at);

CREATE TABLE dashboard_alerts(
  id TEXT PRIMARY KEY, dashboard_id TEXT NOT NULL, workspace_id TEXT NOT NULL, widget_id TEXT NOT NULL, title TEXT NOT NULL,
  measure TEXT, op TEXT NOT NULL, value INTEGER NOT NULL, enabled INTEGER NOT NULL, last_value INTEGER, created_at INTEGER NOT NULL
) STRICT;

-- Only the hash of a share token is kept. The token itself is shown once.
CREATE TABLE dashboard_shares(
  token_hash TEXT PRIMARY KEY, dashboard_id TEXT NOT NULL, workspace_id TEXT NOT NULL, html TEXT NOT NULL,
  created_at INTEGER NOT NULL, revoked_at INTEGER
) STRICT;
CREATE INDEX dashboard_shares_by ON dashboard_shares(dashboard_id);
