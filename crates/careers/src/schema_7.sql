-- A title and city help identify copies, but do not identify a requisition.
DROP INDEX careers_roles_fingerprint;
CREATE INDEX careers_roles_fingerprint ON careers_roles(workspace_id, fingerprint);
ALTER TABLE careers_roles ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;
ALTER TABLE careers_roles ADD COLUMN origin TEXT;

-- One link can be advertised by several independent readers. Keep each observation.
CREATE TABLE careers_sightings(
  workspace_id TEXT NOT NULL, posting_key TEXT NOT NULL, role_id TEXT NOT NULL,
  origin TEXT NOT NULL, external_id TEXT, posting_url TEXT NOT NULL, source_url TEXT, platform TEXT NOT NULL,
  first_seen_at INTEGER NOT NULL, last_seen_at INTEGER NOT NULL, withdrawn_at INTEGER,
  PRIMARY KEY(workspace_id, posting_key, origin)
) STRICT;
CREATE INDEX careers_sightings_role ON careers_sightings(role_id);
CREATE INDEX careers_sightings_origin ON careers_sightings(workspace_id, origin, external_id);
