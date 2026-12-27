-- Independent directories on this engine. Only the host chooses the business workspace.
CREATE TABLE scim_directories(
 id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE,
 room TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;
-- A directory user is not an account. Never publish their identity on workspace feeds.
CREATE TABLE scim_users(
 id TEXT PRIMARY KEY, directory TEXT NOT NULL REFERENCES scim_directories(id) ON DELETE CASCADE,
 username TEXT NOT NULL, lookup TEXT NOT NULL, external_id TEXT,
 state TEXT NOT NULL CHECK(state IN ('active','inactive')), revision TEXT NOT NULL,
 workspace_id TEXT CHECK(workspace_id IS NULL), updated_at INTEGER NOT NULL,
 UNIQUE(directory,lookup), UNIQUE(directory,external_id)
) STRICT;
-- Preserve provenance after deletion. Never free a managed code for ordinary pairing.
ALTER TABLE pairings ADD COLUMN scim_user TEXT;
ALTER TABLE pairings ADD COLUMN scim_revision TEXT;
CREATE INDEX scim_codes ON pairings(scim_user) WHERE scim_user IS NOT NULL;
-- The restoration witness carries devices independently of the pairing table.
ALTER TABLE devices ADD COLUMN scim_user TEXT;
CREATE INDEX scim_devices ON devices(scim_user) WHERE scim_user IS NOT NULL;
