-- A person waits for a routine from a chat: one card that follows one time it runs. No work waits
-- with it, and nothing about the routine is copied or changed.
CREATE TABLE routine_follows(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  routine_id TEXT NOT NULL, occurrence_id TEXT,
  -- Where the routine's history stood when the person asked.
  mark INTEGER NOT NULL, created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX routine_follows_routine ON routine_follows(routine_id);
CREATE INDEX routine_follows_conversation ON routine_follows(conversation_id);
