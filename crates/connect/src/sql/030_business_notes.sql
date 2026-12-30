-- A suggestion is a private draft for the host. Sharing always writes a new
-- owner record, after the last message it must not affect.
CREATE TABLE inbox_business_notes(
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
    binding TEXT NOT NULL,
    text TEXT NOT NULL CHECK(length(text) BETWEEN 1 AND 500),
    proposed_by TEXT,
    after_seq INTEGER NOT NULL
) STRICT;
CREATE INDEX business_notes_account ON inbox_business_notes(workspace_id,connection_id,after_seq);

-- Returning to the same account or restoring old settings cannot revive consent.
CREATE TRIGGER business_notes_account_changed
AFTER UPDATE OF state,account,config,scopes,belongs_type,belongs_id,orphaned,workspace_id,connector ON connections
WHEN OLD.connector IN ('slack','discord','telegram') AND (
    NEW.state <> 'ready' OR OLD.account IS NOT NEW.account OR OLD.config IS NOT NEW.config
    OR OLD.scopes IS NOT NEW.scopes OR OLD.belongs_type IS NOT NEW.belongs_type
    OR OLD.belongs_id IS NOT NEW.belongs_id OR NEW.orphaned
    OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.connector IS NOT NEW.connector)
BEGIN
    DELETE FROM inbox_business_notes WHERE connection_id=OLD.id AND
      (NEW.state='removed' OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.connector IS NOT NEW.connector);
    UPDATE inbox_business_notes SET binding='' WHERE connection_id=OLD.id;
END;
