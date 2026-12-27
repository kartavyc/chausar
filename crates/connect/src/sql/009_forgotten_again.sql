-- Someone who asked to be forgotten wrote again: the new record says so until the owner lifts it.
ALTER TABLE inbox_people ADD COLUMN forgotten_at INTEGER;
ALTER TABLE inbox_people ADD COLUMN lifted_at INTEGER;
ALTER TABLE inbox_people ADD COLUMN lift_reason TEXT;
