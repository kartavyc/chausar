-- The validator and the copy it describes change in one transaction.
ALTER TABLE market_sources ADD COLUMN etag TEXT;
ALTER TABLE market_sources ADD COLUMN refresh_revision INTEGER NOT NULL DEFAULT 0;
-- Only rows reserved together for a new app. Never include reused dependencies.
ALTER TABLE market_packages ADD COLUMN app_install TEXT;
