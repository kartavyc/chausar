-- One optional charge per generation, independent of the quote and any job retries.
ALTER TABLE content_generations ADD COLUMN charge TEXT;
ALTER TABLE content_generations ADD COLUMN paid_run TEXT;
ALTER TABLE content_generations ADD COLUMN paid_units INTEGER NOT NULL DEFAULT 0;
CREATE INDEX content_generations_by_run ON content_generations(workspace_id, paid_run)
    WHERE paid_run IS NOT NULL;
CREATE TABLE content_paid_limits(
  workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
  units INTEGER NOT NULL CHECK(units BETWEEN 0 AND 100)
) STRICT;
