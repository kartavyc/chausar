-- An owner opts in on this engine. A source revision fences work started before a change.
CREATE TABLE cal_reminder_sources(
  calendar_id TEXT PRIMARY KEY REFERENCES cal_calendars(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  binding TEXT NOT NULL,
  revision TEXT NOT NULL UNIQUE,
  selected_at INTEGER NOT NULL,
  checked_at INTEGER,
  issue TEXT CHECK(issue IN ('access', 'connection'))
) STRICT;

-- Keep only the opaque occurrence ID and alert time after an alerted meeting leaves the list.
-- The marker survives refresh, restart and opting back into the same source.
CREATE TABLE cal_reminders(
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  calendar_id TEXT NOT NULL REFERENCES cal_calendars(id) ON DELETE CASCADE,
  title TEXT,
  starts_at INTEGER,
  alerted_at INTEGER,
  CHECK((title IS NULL) = (starts_at IS NULL))
) STRICT;
CREATE INDEX cal_reminders_source ON cal_reminders(calendar_id, starts_at) WHERE starts_at IS NOT NULL;
