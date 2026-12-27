-- The external copy can outlive its conversation and agent while cleanup is pending.
-- No transcript text goes into this table, jobs or receipts.
CREATE TABLE conversation_memory_shares(
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL,
  agent_id TEXT NOT NULL,
  destination TEXT NOT NULL,
  message_ids TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  review_hash TEXT NOT NULL,
  state TEXT NOT NULL,
  job_id TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE(workspace_id, conversation_id, review_hash)
) STRICT;
CREATE INDEX conversation_memory_shares_chat ON conversation_memory_shares(conversation_id, created_at);
CREATE INDEX conversation_memory_shares_agent ON conversation_memory_shares(agent_id);
