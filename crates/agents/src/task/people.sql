-- Keep a revision even when cleared. An earlier view cannot claim a task a
-- second operator has just handed back. No device identifiers leave this host.
CREATE TABLE task_people (
  task_id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
  person_key TEXT,
  from_key TEXT NOT NULL,
  revision TEXT NOT NULL,
  assigned_at INTEGER NOT NULL
) STRICT;
CREATE INDEX task_people_mine ON task_people(person_key,assigned_at DESC);
