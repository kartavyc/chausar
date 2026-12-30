-- Device and actor references belong to the change, even after both devices are gone.
-- Never infer a reference for an older row by matching a display name.
ALTER TABLE device_access_history ADD COLUMN identity TEXT;
