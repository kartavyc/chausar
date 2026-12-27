-- Only a team invitation or an owner's explicit review can bind a device
-- to a personal room. Historical access stays in force but unconfirmed.
ALTER TABLE devices ADD COLUMN team_room TEXT;
ALTER TABLE pairings ADD COLUMN team_room TEXT;
ALTER TABLE pairings ADD COLUMN team_source TEXT;
