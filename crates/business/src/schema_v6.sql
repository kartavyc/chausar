-- The choice applies only to new conversations on Home. It grants no authority.
CREATE TABLE briefing_primary(
  workspace_id TEXT PRIMARY KEY, agent_id TEXT NOT NULL,
  daily INTEGER NOT NULL CHECK(daily IN (0,1,3)), snooze_until INTEGER,
  revision INTEGER NOT NULL
) STRICT;

-- Never copy a name, message, record or suggested prompt here. Each slot stays
-- used for the day even if dismissed, resolved or the chosen agent changes.
CREATE TABLE briefing_updates(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, fingerprint TEXT NOT NULL,
  day TEXT NOT NULL, shown_at INTEGER NOT NULL, reset_at INTEGER NOT NULL,
  state TEXT NOT NULL, updated_at INTEGER NOT NULL,
  UNIQUE(workspace_id, fingerprint)
) STRICT;
CREATE INDEX briefing_updates_day ON briefing_updates(workspace_id, day);
