-- One local observation, not authority to change a booking. Never transferred.
CREATE TABLE cal_booking_checks(
  event_id TEXT PRIMARY KEY REFERENCES cal_events(id) ON DELETE CASCADE,
  version TEXT NOT NULL, observation TEXT NOT NULL
) STRICT;

-- A later edit and undo must not revive a prior check.
CREATE TRIGGER cal_booking_edited AFTER UPDATE ON cal_events
WHEN OLD.workspace_id IS NOT NEW.workspace_id OR OLD.calendar_id IS NOT NEW.calendar_id
  OR OLD.external_id IS NOT NEW.external_id OR OLD.start_at IS NOT NEW.start_at
  OR OLD.end_at IS NOT NEW.end_at OR OLD.all_day IS NOT NEW.all_day
  OR OLD.attendees IS NOT NEW.attendees OR OLD.state IS NOT NEW.state
  OR OLD.title IS NOT NEW.title OR OLD.location IS NOT NEW.location
  OR OLD.description IS NOT NEW.description OR OLD.busy IS NOT NEW.busy
  OR OLD.timezone IS NOT NEW.timezone OR OLD.origin IS NOT NEW.origin
BEGIN
  DELETE FROM cal_booking_checks WHERE event_id=OLD.id;
END;
