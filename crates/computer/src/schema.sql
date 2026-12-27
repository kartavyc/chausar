-- One row per workspace: who is in control of this computer now.
CREATE TABLE computer_control(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL UNIQUE, state TEXT NOT NULL, agent_id TEXT, app TEXT,
  reason TEXT, updated_at INTEGER NOT NULL
) STRICT;

-- Apps the owner allows Chausar to control, by bundle id (or executable path where there is none).
CREATE TABLE computer_apps(
  workspace_id TEXT NOT NULL, app TEXT NOT NULL, name TEXT NOT NULL, allowed INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, app)
) STRICT;

-- Every action taken, for the owner to look back on.
CREATE TABLE computer_actions(
  id INTEGER PRIMARY KEY AUTOINCREMENT, workspace_id TEXT NOT NULL, actor TEXT NOT NULL, app TEXT, action TEXT NOT NULL,
  outcome TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX computer_actions_ws ON computer_actions(workspace_id, id);
