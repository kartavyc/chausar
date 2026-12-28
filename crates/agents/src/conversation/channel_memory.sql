-- Reviewed facts belong to one room. A transcript reset does not delete them.
CREATE TABLE channel_memories(
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  text TEXT NOT NULL CHECK(length(text) BETWEEN 1 AND 500),
  audience TEXT NOT NULL,
  revision TEXT NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX channel_memories_room ON channel_memories(conversation_id,updated_at);
