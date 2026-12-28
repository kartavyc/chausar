-- Host grants are kept apart from conversation metadata, which travels on workspace moves.
CREATE TABLE channel_folders (
  conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
  revision TEXT NOT NULL,
  folders TEXT NOT NULL DEFAULT '[]' CHECK(json_type(folders)='array' AND json_array_length(folders)<=8)
) STRICT, WITHOUT ROWID;

-- Invalidate even an owner review of an empty list. A fresh grant after the
-- audience changes must be based on a new read of this channel.
CREATE TRIGGER channel_folders_seat_added AFTER INSERT ON conversation_agents
WHEN EXISTS(SELECT 1 FROM conversations WHERE id=NEW.conversation_id
  AND kind='group' AND channel_id IS NULL AND parent_id IS NULL)
BEGIN
  INSERT INTO channel_folders(conversation_id, revision) VALUES(NEW.conversation_id, lower(hex(randomblob(16))))
  ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders='[]';
END;

CREATE TRIGGER channel_folders_seat_removed AFTER DELETE ON conversation_agents
WHEN EXISTS(SELECT 1 FROM conversations WHERE id=OLD.conversation_id
  AND kind='group' AND channel_id IS NULL AND parent_id IS NULL)
BEGIN
  INSERT INTO channel_folders(conversation_id, revision) VALUES(OLD.conversation_id, lower(hex(randomblob(16))))
  ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders='[]';
END;

CREATE TRIGGER channel_folders_agent_archived AFTER UPDATE OF state ON agents
WHEN (OLD.state='archived')<>(NEW.state='archived')
BEGIN
  INSERT INTO channel_folders(conversation_id, revision)
  SELECT c.id, lower(hex(randomblob(16))) FROM conversation_agents ca JOIN conversations c ON c.id=ca.conversation_id
  WHERE ca.agent_id=NEW.id AND c.workspace_id=NEW.workspace_id
    AND c.kind='group' AND c.channel_id IS NULL AND c.parent_id IS NULL
  ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders='[]';
END;

CREATE TRIGGER channel_folders_channel_archived AFTER UPDATE OF state ON conversations
WHEN NEW.state='archived' AND OLD.state<>'archived'
  AND OLD.kind='group' AND OLD.channel_id IS NULL AND OLD.parent_id IS NULL
BEGIN
  INSERT INTO channel_folders(conversation_id, revision) VALUES(NEW.id, lower(hex(randomblob(16))))
  ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders='[]';
END;
