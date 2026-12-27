-- A public business fact belongs to one verified sending account on this engine.
-- The connection id is also the row key for forgetting and removing the account.
CREATE TABLE inbox_reply_facts(
  id TEXT PRIMARY KEY REFERENCES connections(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL, account_key TEXT NOT NULL, facts TEXT NOT NULL
) STRICT;
