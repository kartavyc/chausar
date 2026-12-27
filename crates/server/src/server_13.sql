CREATE TABLE device_custom_roles (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  name TEXT NOT NULL COLLATE NOCASE,
  agents TEXT NOT NULL,
  revision INTEGER NOT NULL DEFAULT 1,
  UNIQUE (workspace_id, name)
) STRICT;

-- A null role keeps this workspace closed to agents after an assignment is revoked.
CREATE TABLE device_custom_role_assignments (
  device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  role_id TEXT REFERENCES device_custom_roles(id) ON DELETE SET NULL,
  PRIMARY KEY (device_id, workspace_id)
) STRICT;
CREATE INDEX device_custom_role_members ON device_custom_role_assignments(role_id);
