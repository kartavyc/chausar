-- The token is sealed separately. There is at most one outstanding review on a line.
-- Twilio owns call status. The kernel's receipts own submission and its uncertainty.
CREATE TABLE phone_lines(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL UNIQUE,
  account TEXT NOT NULL UNIQUE, number TEXT NOT NULL UNIQUE, number_sid TEXT NOT NULL,
  incoming INTEGER NOT NULL, connected_at INTEGER NOT NULL, review_hash TEXT
) STRICT;
