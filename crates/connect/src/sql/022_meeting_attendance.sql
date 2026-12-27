-- Keep provider recurrence identity and a fingerprint, never the conference URL.
ALTER TABLE cal_events ADD COLUMN series_id TEXT;
ALTER TABLE cal_events ADD COLUMN conference_digest TEXT;
ALTER TABLE cal_events ADD COLUMN attendance_generation INTEGER NOT NULL DEFAULT 0;

CREATE TABLE cal_attendance_rules(
  workspace_id TEXT NOT NULL,
  calendar_id TEXT NOT NULL REFERENCES cal_calendars(id) ON DELETE CASCADE,
  scope TEXT NOT NULL CHECK(scope IN ('event','series','calendar')),
  target TEXT NOT NULL,
  choice TEXT NOT NULL CHECK(choice IN ('attend','skip')),
  revision TEXT NOT NULL,
  PRIMARY KEY(workspace_id,calendar_id,scope,target)
) STRICT;

CREATE TABLE cal_attendance_grants(
  event_id TEXT PRIMARY KEY REFERENCES cal_events(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  id TEXT NOT NULL UNIQUE,
  connection_id TEXT NOT NULL,
  starts_at INTEGER NOT NULL,
  review TEXT NOT NULL,
  rule_revision TEXT NOT NULL,
  finding TEXT
) STRICT;

-- An edit followed by an undo must still require another consent review.
CREATE TRIGGER cal_attendance_edited AFTER UPDATE ON cal_events
WHEN OLD.workspace_id IS NOT NEW.workspace_id OR OLD.calendar_id IS NOT NEW.calendar_id
  OR OLD.external_id IS NOT NEW.external_id OR OLD.start_at IS NOT NEW.start_at
  OR OLD.end_at IS NOT NEW.end_at OR OLD.all_day IS NOT NEW.all_day
  OR OLD.attendees IS NOT NEW.attendees OR OLD.state IS NOT NEW.state
  OR OLD.title IS NOT NEW.title OR OLD.location IS NOT NEW.location
  OR OLD.description IS NOT NEW.description OR OLD.busy IS NOT NEW.busy
  OR OLD.timezone IS NOT NEW.timezone OR OLD.origin IS NOT NEW.origin
  OR OLD.series_id IS NOT NEW.series_id OR OLD.conference_digest IS NOT NEW.conference_digest
BEGIN
  UPDATE cal_events SET attendance_generation=attendance_generation+1 WHERE id=NEW.id;
  UPDATE cal_attendance_grants
  SET finding=CASE WHEN NEW.state='cancelled' THEN 'cancelled' ELSE 'changed' END
  WHERE event_id=OLD.id AND finding IS NULL;
END;
