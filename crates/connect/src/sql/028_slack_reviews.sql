-- The owner's permission to prepare replies is local and separate from assignment.
-- Its id pins queued work to one uninterrupted grant.
CREATE TABLE inbox_slack_reviews(
  thread_id TEXT PRIMARY KEY REFERENCES inbox_threads(id) ON DELETE CASCADE,
  id TEXT NOT NULL UNIQUE, workspace_id TEXT NOT NULL,
  connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL
) STRICT;
CREATE INDEX slack_reviews_account ON inbox_slack_reviews(connection_id);

CREATE TRIGGER slack_review_route_changed
AFTER UPDATE OF workspace_id,channel,connection_id,external_thread,group_chat,person_id,reply_identity,assigned_agent ON inbox_threads
WHEN OLD.channel='slack' AND (OLD.workspace_id IS NOT NEW.workspace_id OR OLD.channel IS NOT NEW.channel
  OR OLD.connection_id IS NOT NEW.connection_id OR OLD.external_thread IS NOT NEW.external_thread
  OR OLD.group_chat IS NOT NEW.group_chat OR OLD.person_id IS NOT NEW.person_id
  OR OLD.reply_identity IS NOT NEW.reply_identity OR OLD.assigned_agent IS NOT NEW.assigned_agent)
BEGIN DELETE FROM inbox_slack_reviews WHERE thread_id=OLD.id; END;

CREATE TRIGGER slack_review_account_changed
AFTER UPDATE OF state,account,config,belongs_type,belongs_id,orphaned,workspace_id,connector ON connections
WHEN OLD.connector='slack' AND (NEW.state NOT IN ('ready','needs_attention') OR OLD.account IS NOT NEW.account
  OR OLD.config IS NOT NEW.config OR OLD.belongs_type IS NOT NEW.belongs_type
  OR OLD.belongs_id IS NOT NEW.belongs_id OR NEW.orphaned
  OR OLD.workspace_id IS NOT NEW.workspace_id OR OLD.connector IS NOT NEW.connector)
BEGIN DELETE FROM inbox_slack_reviews WHERE connection_id=OLD.id; END;

CREATE TRIGGER slack_review_contact_stopped
AFTER UPDATE OF opted_out_at,forgotten_at ON inbox_people
WHEN NEW.opted_out_at IS NOT NULL OR NEW.forgotten_at IS NOT OLD.forgotten_at
BEGIN DELETE FROM inbox_slack_reviews WHERE thread_id IN
  (SELECT id FROM inbox_threads WHERE workspace_id=OLD.workspace_id AND person_id=OLD.id); END;
