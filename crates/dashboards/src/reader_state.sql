-- Old links have only the dashboard-level target. New links keep the targets of the frozen copy.
ALTER TABLE dashboard_shares ADD COLUMN reader_pages TEXT NOT NULL DEFAULT '[]';

CREATE TABLE dashboard_reader_state(
  dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  page_key TEXT NOT NULL,
  reader TEXT NOT NULL,
  checked INTEGER NOT NULL DEFAULT 0 CHECK(checked IN (0, 1)),
  check_revision INTEGER NOT NULL DEFAULT 0,
  note TEXT NOT NULL DEFAULT '',
  note_revision INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(dashboard_id, page_key, reader)
) STRICT;
CREATE INDEX dashboard_reader_state_ws ON dashboard_reader_state(workspace_id);
