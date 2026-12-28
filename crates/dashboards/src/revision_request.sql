-- One ask of the agent that made a page, for a draft that answers a comment. `scope` is what the
-- owner chose to share and `content` marks exactly what they read before they said yes.
CREATE TABLE dashboard_revision_requests(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
  comment_id TEXT NOT NULL REFERENCES dashboard_comments(id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL, scope TEXT NOT NULL, content TEXT NOT NULL,
  -- The request this one was made after, so a lost answer finds it instead of asking twice.
  after_id TEXT,
  state TEXT NOT NULL CHECK(state IN ('working','ready','failed','stopped')),
  run_id TEXT, revision_id TEXT, left_out INTEGER NOT NULL DEFAULT 0, problem TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX dashboard_revision_requests_working
  ON dashboard_revision_requests(comment_id) WHERE state='working';
CREATE INDEX dashboard_revision_requests_comment ON dashboard_revision_requests(comment_id);
CREATE INDEX dashboard_revision_requests_dashboard ON dashboard_revision_requests(dashboard_id);
