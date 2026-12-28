-- The restriction travels with the document, including after the last revocation.
-- Individual pairings and their grants belong to this engine alone.
ALTER TABLE dashboards ADD COLUMN reviewer_revision TEXT;
CREATE TABLE dashboard_page_reviewers(
  dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
  page_id TEXT NOT NULL,
  device_id TEXT NOT NULL,
  device_revision INTEGER NOT NULL,
  first_version INTEGER NOT NULL CHECK(first_version > 0),
  PRIMARY KEY(dashboard_id, page_id, device_id)
) STRICT;
