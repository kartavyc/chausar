-- An empty slot still has a revision. Revoking and reassigning cannot revive an old review.
CREATE TABLE device_team_admins (
  shared_id TEXT PRIMARY KEY REFERENCES device_teams(shared_id) ON DELETE CASCADE,
  revision TEXT NOT NULL,
  lineage TEXT NOT NULL,
  device_id TEXT UNIQUE REFERENCES devices(id) ON DELETE SET NULL,
  device_revision INTEGER
) STRICT;

-- Per-team retention. Neither server-wide sequence gaps nor private room names belong here.
CREATE TABLE device_team_history (
  shared_id TEXT NOT NULL REFERENCES device_teams(shared_id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  change TEXT NOT NULL,
  PRIMARY KEY (shared_id,seq)
) STRICT;
