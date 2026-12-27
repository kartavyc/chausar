-- Written briefing summaries, kept so the model is asked only when the facts change.
CREATE TABLE briefing_notes(
  workspace_id TEXT NOT NULL, day TEXT NOT NULL, kind TEXT NOT NULL, fingerprint TEXT NOT NULL, summary TEXT NOT NULL,
  at INTEGER NOT NULL, PRIMARY KEY(workspace_id, day, kind)
) STRICT;

-- The monthly money goal drawn on Home.
CREATE TABLE money_goals(
  workspace_id TEXT PRIMARY KEY, currency TEXT NOT NULL, monthly_minor INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
