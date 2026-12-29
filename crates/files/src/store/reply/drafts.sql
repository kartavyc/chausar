CREATE TEMP TABLE IF NOT EXISTS reply_drafts(
    call TEXT PRIMARY KEY, run TEXT NOT NULL, turn INTEGER NOT NULL, chat TEXT NOT NULL,
    input TEXT NOT NULL, key TEXT, file TEXT, bytes BLOB, note TEXT,
    workspace TEXT NOT NULL, agent TEXT NOT NULL, requester TEXT NOT NULL,
    continuation INTEGER NOT NULL, digest TEXT NOT NULL,
    approval TEXT UNIQUE, request TEXT, facts TEXT, pending_key TEXT
) STRICT;
CREATE TEMP TRIGGER IF NOT EXISTS reply_turn_closed AFTER UPDATE OF state,turn ON main.runs
WHEN NEW.turn<>OLD.turn OR NEW.state NOT IN ('working','checking','waiting','done') BEGIN
    -- Only a real, settled approval wait can carry a draft into a new
    -- turn. Leave the original receipt and its turn number untouched.
    UPDATE reply_drafts SET continuation=NEW.turn
    WHERE run=OLD.id AND continuation=OLD.turn AND NEW.turn=OLD.turn+1
      AND NEW.state='working' AND NEW.turn_open AND NOT OLD.turn_open
      AND EXISTS (
        SELECT 1 FROM run_inputs i JOIN run_waits w ON w.run_id=i.run_id AND w.key=i.ref
        JOIN run_calls a ON a.run_id=i.run_id AND i.ref='approval:'||a.approval_id
        JOIN approvals p ON p.id=a.approval_id AND p.workspace_id=NEW.workspace_id
        WHERE i.run_id=NEW.id AND i.turn IS NULL AND i.kind IN ('news','status')
          AND w.kind='approval' AND w.state='met' AND a.state IN ('done','failed')
          AND p.actor->>'$.run_id'=NEW.id AND p.actor->>'$.agent_id'=NEW.agent_id
      ) AND NOT EXISTS (
        SELECT 1 FROM run_inputs i WHERE i.run_id=NEW.id AND i.turn IS NULL
        AND (i.kind NOT IN ('news','status') OR coalesce(i.ref,'') NOT LIKE 'approval:%')
      );
    DELETE FROM reply_drafts WHERE run=OLD.id AND
       (continuation<>NEW.turn OR NEW.state NOT IN ('working','checking','waiting','done'));
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_run_removed AFTER DELETE ON main.runs BEGIN
    DELETE FROM reply_drafts WHERE run=OLD.id;
END;
-- A missing revision invalidates the whole private history. Use the original
-- normalized key here. A durable call can have a redacted name or be gone.
-- Clear the remaining rows without recursively deleting the history.
CREATE TEMP TRIGGER IF NOT EXISTS reply_history_lost AFTER DELETE ON reply_drafts
WHEN OLD.key IS NOT NULL BEGIN
    UPDATE reply_drafts SET file=NULL,bytes=NULL,note=NULL,key=NULL,input='{}',digest=''
        WHERE run=OLD.run AND key=OLD.key;
END;
-- The host writes output before moving started/asked to done. Only a
-- completed write must already have the exact staged file as its output.
CREATE TEMP TRIGGER IF NOT EXISTS reply_call_lost AFTER UPDATE OF state,replay,digest,output ON main.run_calls
WHEN NEW.state IN ('failed','lost') OR NEW.replay OR NEW.digest<>OLD.digest
    OR (OLD.state='done' AND NEW.state<>'done')
    OR (NEW.state='done' AND EXISTS (
        SELECT 1 FROM reply_drafts WHERE call=OLD.id AND file IS NOT NULL AND file IS NOT NEW.output
    )) BEGIN
    DELETE FROM reply_drafts WHERE run=OLD.run_id AND turn=OLD.turn AND call=OLD.id;
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_approval_ended AFTER UPDATE OF state ON main.approvals
WHEN NEW.state NOT IN ('pending','approved') BEGIN
    DELETE FROM reply_drafts WHERE approval=NEW.id AND NEW.state<>'done';
    UPDATE reply_drafts SET request=NULL,facts=NULL WHERE approval=NEW.id;
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_call_removed AFTER DELETE ON main.run_calls BEGIN
    DELETE FROM reply_drafts WHERE call=OLD.id;
END;
-- A later save or rename claims this name even if it is subsequently
-- removed. Releasing an old answer must never recreate a deleted file.
CREATE TEMP TRIGGER IF NOT EXISTS reply_name_taken AFTER INSERT ON main.files WHEN NEW.state='live' BEGIN
    DELETE FROM reply_drafts WHERE workspace=NEW.workspace_id AND
        (pending_key=NEW.key OR (key=NEW.key AND file->>'$.id'<>NEW.id));
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_name_moved AFTER UPDATE OF key,state ON main.files WHEN NEW.state='live' BEGIN
    DELETE FROM reply_drafts WHERE workspace=NEW.workspace_id AND
        (pending_key=NEW.key OR (key=NEW.key AND file->>'$.id'<>NEW.id));
END;
CREATE TEMP TRIGGER IF NOT EXISTS reply_request_removed AFTER DELETE ON main.messages BEGIN
    DELETE FROM reply_drafts WHERE chat=OLD.conversation_id AND
        (run=OLD.run_id AND turn=OLD.turn OR EXISTS (
           SELECT 1 FROM run_inputs i WHERE i.run_id=reply_drafts.run AND i.kind='message' AND i.ref=OLD.id));
END;
