-- A channel is not a branch. There is no inherited transcript, summary or session.
ALTER TABLE conversations ADD COLUMN channel_id TEXT REFERENCES conversations(id) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX conversations_channel ON conversations(workspace_id,channel_id) WHERE channel_id IS NOT NULL;
-- Only a discussion archived along with its channel has a state to return to.
ALTER TABLE conversations ADD COLUMN before_channel_archive TEXT CHECK(before_channel_archive IN ('open','paused'));
ALTER TABLE conversations ADD COLUMN channel_purpose TEXT NOT NULL DEFAULT '';
ALTER TABLE conversations ADD COLUMN channel_folder TEXT NOT NULL DEFAULT '';
ALTER TABLE conversations ADD COLUMN channel_picture TEXT;
ALTER TABLE conversations ADD COLUMN channel_revision TEXT NOT NULL DEFAULT '';
ALTER TABLE conversations ADD COLUMN channel_quiet INTEGER NOT NULL DEFAULT 0;
