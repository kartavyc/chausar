-- Review is personal to the request's sender. Neither the request nor the
-- result is copied here. Retain the post ID even if the message is removed.
CREATE TABLE chat_follow_ups(
  id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  request_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  parent_run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL,
  post_id TEXT,
  state TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX chat_follow_ups_ws ON chat_follow_ups(workspace_id, state, updated_at);
CREATE INDEX chat_follow_ups_request ON chat_follow_ups(request_id);
