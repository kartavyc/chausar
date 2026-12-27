-- Pre-existing links retain the original access rules.
ALTER TABLE dashboard_shares ADD COLUMN code_hash TEXT;
ALTER TABLE dashboard_shares ADD COLUMN expires_at INTEGER;
