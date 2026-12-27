-- The occurrence and owner's visit travel with the chat. Paired readers'
-- visits stay on this engine with their private read positions.
ALTER TABLE conversations ADD COLUMN routine_run_id TEXT;
ALTER TABLE conversations ADD COLUMN owner_visited_at INTEGER;
ALTER TABLE conversations ADD COLUMN auto_archived_at INTEGER;
ALTER TABLE conversation_reads ADD COLUMN visited_at INTEGER;
CREATE INDEX conversations_routine ON conversations(routine_run_id) WHERE routine_run_id IS NOT NULL;
