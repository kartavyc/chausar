-- The run that first put a page on a dashboard. Its chat is asked of the agents module every time.
CREATE TABLE dashboard_page_origins(
  dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  page_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  agent_id TEXT NOT NULL,
  run_id TEXT NOT NULL,
  PRIMARY KEY(dashboard_id, page_id)
) STRICT;
CREATE INDEX dashboard_page_origins_ws ON dashboard_page_origins(workspace_id);

-- A routine the owner approved on one version of a page, for the agent and chat the page came from.
CREATE TABLE dashboard_page_routines(
  dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  page_id TEXT NOT NULL,
  routine_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  agent_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL,
  approved_at INTEGER NOT NULL,
  PRIMARY KEY(dashboard_id, page_id, routine_id)
) STRICT;
CREATE INDEX dashboard_page_routines_ws ON dashboard_page_routines(workspace_id);
