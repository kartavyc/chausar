-- Leave existing tabs, manually stopped pages and crash recovery alone. Only
-- clean, sleeping agent pages can receive an expiry time.
ALTER TABLE browser_tabs ADD COLUMN keep_open INTEGER NOT NULL DEFAULT 1 CHECK (keep_open IN (0,1));
ALTER TABLE browser_tabs ADD COLUMN idle_close_at INTEGER;
CREATE INDEX browser_tabs_idle ON browser_tabs(idle_close_at) WHERE idle_close_at IS NOT NULL;
