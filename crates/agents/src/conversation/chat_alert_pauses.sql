ALTER TABLE channel_alert_preferences ADD COLUMN paused_until INTEGER CHECK(paused_until>=0);
ALTER TABLE channel_alert_preferences ADD COLUMN pause_revision TEXT NOT NULL DEFAULT '';
