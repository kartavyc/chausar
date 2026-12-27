-- The chat that was told this paid order was still open when its work stopped, and the last thing it
-- was told about how the order ended. Both change with the state, so nothing is told twice.
ALTER TABLE content_generations ADD COLUMN chat_id TEXT;
ALTER TABLE content_generations ADD COLUMN chat_told TEXT;
