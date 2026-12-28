-- Only a redeemed direct pairing creates a proof. It never travels with a workspace.
CREATE TABLE inbox_telegram_pairs(
  thread_id TEXT PRIMARY KEY REFERENCES inbox_threads(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL, connection_id TEXT NOT NULL REFERENCES connections(id) ON DELETE CASCADE,
  identity_id TEXT NOT NULL REFERENCES inbox_identities(id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL, stamp TEXT NOT NULL, device TEXT, grant_hash TEXT,
  UNIQUE(workspace_id,connection_id,identity_id)
) STRICT;
CREATE INDEX telegram_pair_agent ON inbox_telegram_pairs(workspace_id,agent_id);

CREATE TABLE inbox_telegram_groups(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  pair_id TEXT NOT NULL REFERENCES inbox_telegram_pairs(thread_id) ON DELETE CASCADE,
  thread_id TEXT NOT NULL REFERENCES inbox_threads(id) ON DELETE CASCADE,
  chat TEXT NOT NULL, topic TEXT NOT NULL, state TEXT NOT NULL, updated_at INTEGER NOT NULL,
  device TEXT, grant_hash TEXT,
  UNIQUE(thread_id,topic,pair_id)
) STRICT;
CREATE INDEX telegram_member_groups ON inbox_telegram_groups(pair_id);

-- Never copy the message. Removing either permission or forgetting the original removes access.
CREATE TABLE inbox_telegram_routes(
  workspace_id TEXT NOT NULL,
  message_id TEXT NOT NULL REFERENCES inbox_messages(id) ON DELETE CASCADE,
  sender TEXT NOT NULL REFERENCES inbox_telegram_groups(id) ON DELETE CASCADE,
  recipient TEXT NOT NULL REFERENCES inbox_telegram_groups(id) ON DELETE CASCADE,
  PRIMARY KEY(message_id,recipient)
) STRICT;
CREATE INDEX telegram_routes_sender ON inbox_telegram_routes(sender);
CREATE INDEX telegram_routes_recipient ON inbox_telegram_routes(recipient);

-- Changing a route and changing it back must not restore a prior approval.
CREATE TRIGGER telegram_thread_changed
AFTER UPDATE OF workspace_id,channel,connection_id,external_thread,group_chat,person_id,reply_identity,assigned_agent ON inbox_threads
WHEN OLD.workspace_id IS NOT NEW.workspace_id OR OLD.channel IS NOT NEW.channel
  OR OLD.connection_id IS NOT NEW.connection_id OR OLD.external_thread IS NOT NEW.external_thread
  OR OLD.group_chat IS NOT NEW.group_chat OR OLD.person_id IS NOT NEW.person_id
  OR OLD.reply_identity IS NOT NEW.reply_identity
  OR (OLD.group_chat=0 AND OLD.assigned_agent IS NOT NEW.assigned_agent)
BEGIN
  DELETE FROM inbox_telegram_pairs WHERE thread_id=OLD.id;
  DELETE FROM inbox_telegram_groups WHERE thread_id=OLD.id;
END;

CREATE TRIGGER telegram_identity_changed
AFTER UPDATE OF person_id,address,channel,workspace_id ON inbox_identities
WHEN OLD.person_id IS NOT NEW.person_id OR OLD.address IS NOT NEW.address
  OR OLD.channel IS NOT NEW.channel OR OLD.workspace_id IS NOT NEW.workspace_id
BEGIN
  DELETE FROM inbox_telegram_pairs WHERE identity_id=OLD.id;
END;
