CREATE TABLE cal_calendars(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, connection_id TEXT, external_id TEXT, name TEXT NOT NULL,
  timezone TEXT NOT NULL, color TEXT, is_primary INTEGER NOT NULL, writable INTEGER NOT NULL, synced_at INTEGER,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX cal_calendars_ext ON cal_calendars(workspace_id, connection_id, external_id) WHERE connection_id IS NOT NULL;

CREATE TABLE cal_events(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, calendar_id TEXT NOT NULL REFERENCES cal_calendars(id),
  external_id TEXT, title TEXT NOT NULL, description TEXT, location TEXT, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
  all_day INTEGER NOT NULL, timezone TEXT NOT NULL, attendees TEXT NOT NULL, busy INTEGER NOT NULL, state TEXT NOT NULL,
  object_id TEXT, origin TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX cal_events_range ON cal_events(workspace_id, start_at, end_at);
CREATE UNIQUE INDEX cal_events_ext ON cal_events(calendar_id, external_id) WHERE external_id IS NOT NULL;
