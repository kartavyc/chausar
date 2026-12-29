-- A NULL kind preserves the original one-per-reader default. Return links live
-- only on the private row. They are neither parents nor prompt references.
ALTER TABLE conversations ADD COLUMN member_thread TEXT CHECK(member_thread IN ('named','follow_up'));
ALTER TABLE conversations ADD COLUMN member_source TEXT REFERENCES messages(id) ON DELETE SET NULL;
CREATE INDEX member_thread_source ON conversations(member_source) WHERE member_source IS NOT NULL;
CREATE INDEX member_threads ON conversations(workspace_id,origin,last_at)
    WHERE origin GLOB 'model-client:member:*';

-- An edited message might now be about a different customer. Leave the
-- private history intact, but never reopen it from the replacement text.
CREATE TRIGGER member_source_changed AFTER UPDATE OF text,edited_at,state,conversation_id ON messages
WHEN NEW.text IS NOT OLD.text OR NEW.edited_at IS NOT OLD.edited_at
    OR NEW.state IS NOT OLD.state OR NEW.conversation_id IS NOT OLD.conversation_id
BEGIN
    UPDATE conversations SET member_source=NULL WHERE member_source=OLD.id;
END;
