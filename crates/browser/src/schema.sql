-- Browser profiles: each is its own Chrome user-data folder under the engine home.
CREATE TABLE browser_profiles(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL, agent_id TEXT,
  headless INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX browser_profiles_agent ON browser_profiles(workspace_id, kind, coalesce(agent_id,'')) WHERE kind IN ('shared','agent');

-- Tabs outlive the browser process: their address is restored when the profile starts again.
CREATE TABLE browser_tabs(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, profile_id TEXT NOT NULL, agent_id TEXT, url TEXT NOT NULL,
  title TEXT NOT NULL, state TEXT NOT NULL, reason TEXT, opener TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX browser_tabs_ws ON browser_tabs(workspace_id, state);

-- Every step taken in a tab, so it can be replayed or turned into a workflow.
CREATE TABLE browser_steps(
  id INTEGER PRIMARY KEY AUTOINCREMENT, tab_id TEXT NOT NULL, workspace_id TEXT NOT NULL, action TEXT NOT NULL,
  url TEXT NOT NULL, actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX browser_steps_tab ON browser_steps(tab_id, id);

CREATE TABLE browser_history(
  id INTEGER PRIMARY KEY AUTOINCREMENT, tab_id TEXT NOT NULL, workspace_id TEXT NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX browser_history_ws ON browser_history(workspace_id, id);

CREATE TABLE browser_annotations(
  id TEXT PRIMARY KEY, tab_id TEXT NOT NULL, workspace_id TEXT NOT NULL, note TEXT NOT NULL, ref TEXT, rect TEXT,
  element TEXT, url TEXT NOT NULL, image_file TEXT, by TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX browser_annotations_tab ON browser_annotations(tab_id, created_at);

CREATE TABLE browser_downloads(
  id TEXT PRIMARY KEY, tab_id TEXT, workspace_id TEXT NOT NULL, url TEXT NOT NULL, name TEXT NOT NULL,
  file_id TEXT, path TEXT, state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE browser_site_permissions(
  workspace_id TEXT NOT NULL, profile_id TEXT NOT NULL, origin TEXT NOT NULL, permission TEXT NOT NULL, setting TEXT NOT NULL,
  updated_at INTEGER NOT NULL, PRIMARY KEY(profile_id, origin, permission)
) STRICT;
