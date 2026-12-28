CREATE TABLE channel_alert_preferences (
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  reader TEXT NOT NULL,
  mode TEXT NOT NULL CHECK(mode IN ('default','finished','quiet')),
  revision TEXT NOT NULL,
  PRIMARY KEY (conversation_id, reader)
) STRICT, WITHOUT ROWID;

CREATE INDEX runs_recent_updates ON runs(workspace_id, updated_at);
