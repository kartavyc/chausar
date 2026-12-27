-- The original recipient stays the same when Home's primary agent changes.
-- Older suggestions have no known recipient. Only the primary may see them in chat.
ALTER TABLE briefing_updates ADD COLUMN agent_id TEXT;
ALTER TABLE briefing_updates ADD COLUMN snooze_until INTEGER;
-- Both decisions retire the Home suggestion, never its source.
ALTER TABLE briefing_updates ADD COLUMN resolution TEXT CHECK(resolution IN ('completed','dismissed'));
