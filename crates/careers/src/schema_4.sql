-- NULL is the built-in calendar, including previously confirmed interviews.
ALTER TABLE careers_interviews ADD COLUMN calendar_target TEXT;
ALTER TABLE careers_interviews ADD COLUMN calendar_error TEXT;
