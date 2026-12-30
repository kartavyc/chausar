-- A null scope keeps the original saved teammate grant. It never includes extra devices.
ALTER TABLE device_team_admins ADD COLUMN scope TEXT;
