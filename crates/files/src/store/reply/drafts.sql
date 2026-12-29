CREATE TEMP TABLE IF NOT EXISTS reply_drafts(
    call TEXT PRIMARY KEY, run TEXT NOT NULL, turn INTEGER NOT NULL, chat TEXT NOT NULL,
    input TEXT NOT NULL, key TEXT, file TEXT, bytes BLOB, note TEXT
) STRICT;
CREATE TEMP TRIGGER IF NOT EXISTS reply_turn_closed AFTER UPDATE OF state,turn ON main.runs
WHEN NEW.turn<>OLD.turn OR NEW.state NOT IN ('working','checking','done') BEGIN
    DELETE FROM reply_drafts WHERE run=OLD.id;
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_run_removed AFTER DELETE ON main.runs BEGIN
    DELETE FROM reply_drafts WHERE run=OLD.id;
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_call_lost AFTER UPDATE OF state,replay,digest ON main.run_calls
WHEN NEW.state IN ('failed','lost') OR NEW.replay OR NEW.digest='' BEGIN
    DELETE FROM reply_drafts WHERE run=OLD.run_id AND turn=OLD.turn AND call=OLD.id;
END;
-- A later save or rename claims this name even if it is subsequently
-- removed. Releasing an old answer must never recreate a deleted file.
CREATE TEMP TRIGGER IF NOT EXISTS reply_name_taken AFTER INSERT ON main.files WHEN NEW.state='live' BEGIN
    DELETE FROM reply_drafts WHERE key=NEW.key AND file->>'$.workspace_id'=NEW.workspace_id
        AND file->>'$.id'<>NEW.id;
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_name_moved AFTER UPDATE OF key,state ON main.files WHEN NEW.state='live' BEGIN
    DELETE FROM reply_drafts WHERE key=NEW.key AND file->>'$.workspace_id'=NEW.workspace_id
        AND file->>'$.id'<>NEW.id;
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_request_removed AFTER DELETE ON main.messages BEGIN
    DELETE FROM reply_drafts WHERE chat=OLD.conversation_id AND
        (run=OLD.run_id AND turn=OLD.turn OR EXISTS (
           SELECT 1 FROM run_inputs i WHERE i.run_id=reply_drafts.run AND i.kind='message' AND i.ref=OLD.id));
END;
