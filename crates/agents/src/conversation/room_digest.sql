CREATE TABLE room_digest_senders(
  workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  sender_id TEXT NOT NULL, name TEXT NOT NULL, revision TEXT NOT NULL DEFAULT '',
  hours INTEGER CHECK (hours BETWEEN 1 AND 720), count_unread INTEGER NOT NULL DEFAULT 1,
  PRIMARY KEY(conversation_id, sender_id)
) STRICT;

CREATE TABLE room_digest_updates(
  message_id TEXT UNIQUE REFERENCES messages(id) ON DELETE SET NULL,
  workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  sender_id TEXT NOT NULL, request_key TEXT NOT NULL,
  due_at INTEGER, digest_id TEXT REFERENCES messages(id) ON DELETE SET NULL,
  CHECK (due_at IS NULL OR digest_id IS NULL),
  PRIMARY KEY(conversation_id, sender_id, request_key)
) STRICT;
CREATE INDEX room_digest_pending ON room_digest_updates(conversation_id, sender_id, due_at, message_id)
  WHERE due_at IS NOT NULL;
CREATE INDEX room_digest_recover ON room_digest_updates(workspace_id) WHERE due_at IS NOT NULL;
CREATE INDEX room_digest_entries ON room_digest_updates(digest_id) WHERE digest_id IS NOT NULL;

-- Retain the event key even when the original is deleted, so a retry cannot bring it back.
CREATE TRIGGER room_digest_update_removed AFTER UPDATE OF message_id ON room_digest_updates
WHEN new.message_id IS NULL BEGIN
  UPDATE room_digest_updates SET due_at=NULL,digest_id=NULL
  WHERE conversation_id=new.conversation_id AND sender_id=new.sender_id AND request_key=new.request_key;
END;
