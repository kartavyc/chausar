CREATE TABLE computer_machines(
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  scope TEXT NOT NULL CHECK(scope IN ('private','shared')),
  agent_id TEXT,
  backend_id TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('queued','starting','running','stopping','stopped')),
  generation INTEGER NOT NULL DEFAULT 0 CHECK(generation>=0),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  running_since INTEGER,
  last_used_at INTEGER,
  metering TEXT NOT NULL CHECK(metering IN ('unknown','running','always')),
  provider_active INTEGER CHECK(provider_active IN (0,1)),
  disk_seen INTEGER NOT NULL DEFAULT 0 CHECK(disk_seen IN (0,1)),
  disk_used_bytes INTEGER,
  disk_free_bytes INTEGER,
  error TEXT,
  CHECK((scope='private' AND agent_id IS NOT NULL) OR (scope='shared' AND agent_id IS NULL)),
  CHECK((disk_used_bytes IS NULL AND disk_free_bytes IS NULL) OR
        (disk_used_bytes IS NOT NULL AND disk_free_bytes IS NOT NULL AND disk_used_bytes>=0 AND disk_free_bytes>=0)),
  UNIQUE(workspace_id,id)
) STRICT;
CREATE UNIQUE INDEX computer_machine_private ON computer_machines(workspace_id,agent_id) WHERE scope='private';
CREATE UNIQUE INDEX computer_machine_shared ON computer_machines(workspace_id) WHERE scope='shared';

CREATE TABLE computer_machine_assignments(
  workspace_id TEXT NOT NULL,
  agent_id TEXT NOT NULL,
  machine_id TEXT NOT NULL,
  layout_generation INTEGER,
  PRIMARY KEY(workspace_id,agent_id),
  FOREIGN KEY(workspace_id,machine_id) REFERENCES computer_machines(workspace_id,id)
) STRICT;
CREATE INDEX computer_machine_members ON computer_machine_assignments(workspace_id,machine_id);

CREATE TRIGGER computer_machine_owner_immutable
BEFORE UPDATE OF id,workspace_id,scope,agent_id,backend_id ON computer_machines
WHEN OLD.id IS NOT NEW.id OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.scope IS NOT NEW.scope
  OR OLD.agent_id IS NOT NEW.agent_id OR OLD.backend_id IS NOT NEW.backend_id
BEGIN
  SELECT RAISE(ABORT, 'remote computer ownership is immutable');
END;

CREATE TRIGGER computer_machine_assignment_scope
BEFORE INSERT ON computer_machine_assignments
WHEN NOT EXISTS (
  SELECT 1 FROM computer_machines m WHERE m.id=NEW.machine_id AND m.workspace_id=NEW.workspace_id
  AND (m.scope='shared' OR m.agent_id=NEW.agent_id)
)
BEGIN
  SELECT RAISE(ABORT, 'remote computer assignment has a different owner');
END;

CREATE TRIGGER computer_machine_assignment_immutable
BEFORE UPDATE OF workspace_id,agent_id,machine_id ON computer_machine_assignments
BEGIN
  SELECT RAISE(ABORT, 'replace remote computer assignments when switching');
END;
