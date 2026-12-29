-- Ordinary room notes survive a clear. A note based on a particular
-- message must disappear with that version, including privacy erasure.
ALTER TABLE channel_memories ADD COLUMN source_id TEXT REFERENCES messages(id) ON DELETE CASCADE;
ALTER TABLE channel_memories ADD COLUMN source_updated_at INTEGER;
CREATE INDEX channel_memory_source ON channel_memories(source_id) WHERE source_id IS NOT NULL;

CREATE TRIGGER channel_memory_source_changed AFTER UPDATE OF text,updated_at,state ON messages
WHEN NEW.updated_at IS NOT OLD.updated_at OR NEW.text IS NOT OLD.text OR NEW.state IS NOT OLD.state
BEGIN
    DELETE FROM channel_memories WHERE source_id=OLD.id;
END;
