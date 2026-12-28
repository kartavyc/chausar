-- A continuation can still be in queued_messages when the sender retries.
-- Bind the receipt to the conversation, independently of transcript delivery.
CREATE TABLE channel_continuations(
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  request_key TEXT NOT NULL, fingerprint TEXT NOT NULL, message_id TEXT NOT NULL,
  response TEXT NOT NULL,
  PRIMARY KEY(conversation_id,request_key)
) STRICT;
