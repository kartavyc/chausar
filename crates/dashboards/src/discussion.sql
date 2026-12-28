-- Comments written before this have no version, because which one was on screen is not known.
ALTER TABLE dashboard_comments ADD COLUMN version INTEGER;
ALTER TABLE dashboard_comments ADD COLUMN state TEXT NOT NULL DEFAULT 'open' CHECK(state IN ('open','resolved'));
ALTER TABLE dashboard_comments ADD COLUMN stamp INTEGER NOT NULL DEFAULT 0;
ALTER TABLE dashboard_comments ADD COLUMN resolved_by TEXT;
ALTER TABLE dashboard_comments ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;

CREATE TABLE dashboard_revisions(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
  comment_id TEXT NOT NULL REFERENCES dashboard_comments(id) ON DELETE CASCADE,
  base_version INTEGER NOT NULL, doc TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('ready','published','discarded')),
  actor TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, result_version INTEGER
) STRICT;
CREATE UNIQUE INDEX dashboard_revisions_ready ON dashboard_revisions(comment_id) WHERE state='ready';
CREATE INDEX dashboard_revisions_by ON dashboard_revisions(dashboard_id);
