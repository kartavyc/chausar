ALTER TABLE devices ADD COLUMN handoff_revision INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER device_handoff_revision
AFTER UPDATE OF role, revoked_at, name, workspaces, team_room, scim_user, platform ON devices
WHEN OLD.role IS NOT NEW.role OR OLD.revoked_at IS NOT NEW.revoked_at OR OLD.name IS NOT NEW.name
  OR OLD.workspaces IS NOT NEW.workspaces OR OLD.team_room IS NOT NEW.team_room
  OR OLD.scim_user IS NOT NEW.scim_user OR OLD.platform IS NOT NEW.platform
BEGIN
  UPDATE devices SET handoff_revision=handoff_revision+1 WHERE id=NEW.id;
END;

CREATE TABLE team_name_offers (
  id TEXT PRIMARY KEY,
  workspace_id TEXT CHECK(workspace_id IS NULL),
  shared_id TEXT NOT NULL UNIQUE REFERENCES workspaces(id) ON DELETE CASCADE,
  workspace_name TEXT NOT NULL,
  owner_account_id TEXT NOT NULL REFERENCES email_accounts(id) ON DELETE CASCADE,
  owner_generation TEXT NOT NULL,
  account_id TEXT NOT NULL REFERENCES email_accounts(id) ON DELETE CASCADE,
  device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  device_revision INTEGER NOT NULL,
  lineage TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('pending','accepted','cancelled','expired'))
) STRICT;

CREATE TABLE team_name_grants (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL UNIQUE REFERENCES workspaces(id) ON DELETE CASCADE,
  account_id TEXT NOT NULL REFERENCES email_accounts(id) ON DELETE CASCADE,
  device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  device_revision INTEGER NOT NULL,
  lineage TEXT NOT NULL,
  accepted_at INTEGER NOT NULL
) STRICT;
