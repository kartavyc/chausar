-- Keep the underlying agent_id for account continuity and historical records.
-- Older turns retain the attribution recorded at the time.
ALTER TABLE usage_records ADD COLUMN usage_group TEXT CHECK (usage_group IS NULL OR usage_group = '@workflow-model');
