-- When the owner wants the daily briefing, as JSON (see briefing_send.rs).
CREATE TABLE briefing_settings(
  workspace_id TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL
) STRICT;

-- One row per workspace, local day and kind: what was sent, or why nothing was. The key is what
-- keeps a briefing to once a day however often the engine starts.
CREATE TABLE briefing_sends(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, day TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL,
  summary TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(workspace_id, day, kind)
) STRICT;

-- Money at stake in an insight, for putting the most valuable first.
ALTER TABLE insights ADD COLUMN worth_minor INTEGER;
ALTER TABLE insights ADD COLUMN worth_currency TEXT;

-- Subjects the owner asked Chausar to watch: a page, a competitor or a market.
CREATE TABLE watches(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, subject TEXT NOT NULL, kind TEXT NOT NULL, url TEXT, query TEXT,
  tool TEXT NOT NULL, state TEXT NOT NULL, last_checked_at INTEGER, last_digest TEXT, last_text TEXT, last_source TEXT,
  last_note TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX watches_ws ON watches(workspace_id, state);
