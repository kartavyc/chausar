CREATE TABLE agent_notification_preferences (
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  reader TEXT NOT NULL,
  mode TEXT NOT NULL CHECK(mode IN ('inherit','everything','needs_you','nothing')),
  revision TEXT NOT NULL,
  PRIMARY KEY (agent_id, reader)
) STRICT, WITHOUT ROWID;
