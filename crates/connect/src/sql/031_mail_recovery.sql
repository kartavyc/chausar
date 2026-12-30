-- Only opaque identities and the compare-and-swap generation live here. The
-- private editor contents use the host vault, never the outgoing message log.
CREATE TABLE inbox_mail_recovery(
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    thread_id TEXT NOT NULL REFERENCES inbox_threads(id) ON DELETE CASCADE,
    connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
    version TEXT NOT NULL,
    source_draft TEXT
) STRICT;
CREATE INDEX mail_recovery_thread ON inbox_mail_recovery(thread_id);
CREATE INDEX mail_recovery_account ON inbox_mail_recovery(connection_id);

CREATE TRIGGER mail_recovery_erased AFTER DELETE ON inbox_mail_recovery
BEGIN
    DELETE FROM secrets WHERE name='mail-reply:' || OLD.id;
END;

-- Returning to a previously used mailbox or recipient cannot revive its words.
CREATE TRIGGER mail_recovery_account_changed
AFTER UPDATE OF state,account,config,method,belongs_type,belongs_id,orphaned,workspace_id,connector ON connections
WHEN OLD.connector IN ('mail','gmail','outlook') AND (
    NEW.state IN ('removed','expired','signing_in') OR OLD.account IS NOT NEW.account
    OR OLD.config IS NOT NEW.config OR OLD.method IS NOT NEW.method
    OR OLD.belongs_type IS NOT NEW.belongs_type OR OLD.belongs_id IS NOT NEW.belongs_id
    OR NEW.orphaned OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.connector IS NOT NEW.connector)
BEGIN
    DELETE FROM inbox_mail_recovery WHERE connection_id=OLD.id;
END;

CREATE TRIGGER mail_recovery_route_changed
AFTER UPDATE OF workspace_id,channel,connection_id,external_thread,person_id,reply_identity,group_chat ON inbox_threads
WHEN OLD.workspace_id IS NOT NEW.workspace_id OR OLD.channel IS NOT NEW.channel
    OR OLD.connection_id IS NOT NEW.connection_id OR OLD.external_thread IS NOT NEW.external_thread
    OR OLD.person_id IS NOT NEW.person_id OR OLD.reply_identity IS NOT NEW.reply_identity
    OR OLD.group_chat IS NOT NEW.group_chat
BEGIN
    DELETE FROM inbox_mail_recovery WHERE thread_id=OLD.id;
END;

-- A copied draft is no longer a source once the original is sent or discarded.
CREATE TRIGGER mail_recovery_source_changed AFTER UPDATE OF state ON inbox_outbox
WHEN OLD.state='draft' AND NEW.state!='draft'
BEGIN
    DELETE FROM inbox_mail_recovery WHERE thread_id=OLD.thread_id AND source_draft=OLD.id;
END;

CREATE TRIGGER mail_recovery_recipient_changed
AFTER UPDATE OF address,person_id,channel,workspace_id ON inbox_identities
WHEN OLD.address IS NOT NEW.address OR OLD.person_id IS NOT NEW.person_id
    OR OLD.channel IS NOT NEW.channel OR OLD.workspace_id IS NOT NEW.workspace_id
BEGIN
    DELETE FROM inbox_mail_recovery WHERE thread_id IN
        (SELECT id FROM inbox_threads WHERE reply_identity=OLD.id);
END;

CREATE TRIGGER mail_recovery_contact_stopped
AFTER UPDATE OF opted_out_at,forgotten_at ON inbox_people
WHEN NEW.opted_out_at IS NOT NULL OR NEW.forgotten_at IS NOT OLD.forgotten_at
BEGIN
    DELETE FROM inbox_mail_recovery WHERE thread_id IN
        (SELECT id FROM inbox_threads WHERE person_id=OLD.id);
END;
