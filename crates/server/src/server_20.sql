-- Keep a separate restriction record so losing the last role never reopens access.
CREATE UNIQUE INDEX device_custom_roles_workspace_id ON device_custom_roles(workspace_id, id);

CREATE TABLE device_custom_role_grants (
  device_id TEXT NOT NULL,
  workspace_id TEXT NOT NULL,
  role_id TEXT NOT NULL,
  PRIMARY KEY (device_id, workspace_id, role_id),
  FOREIGN KEY (device_id, workspace_id)
    REFERENCES device_custom_role_assignments(device_id, workspace_id) ON DELETE CASCADE,
  FOREIGN KEY (workspace_id, role_id)
    REFERENCES device_custom_roles(workspace_id, id) ON DELETE CASCADE
) STRICT;
CREATE INDEX device_custom_role_grants_members ON device_custom_role_grants(workspace_id, role_id);

INSERT INTO device_custom_role_grants(device_id, workspace_id, role_id)
SELECT a.device_id, a.workspace_id, a.role_id FROM device_custom_role_assignments a
JOIN device_custom_roles r ON r.workspace_id=a.workspace_id AND r.id=a.role_id;

DROP INDEX device_custom_role_members;
ALTER TABLE device_custom_role_assignments DROP COLUMN role_id;
