-- Plain copy for a team on one sending account. No attachments, personal
-- signatures, recipient references or instruction language are stored here.
CREATE TABLE inbox_reply_library(
  id TEXT PRIMARY KEY REFERENCES connections(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL, account_key TEXT NOT NULL,
  replies TEXT NOT NULL, signature TEXT NOT NULL
) STRICT;
