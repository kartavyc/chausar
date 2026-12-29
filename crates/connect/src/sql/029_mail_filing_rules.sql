-- Local to this mailbox. Keep the revision even when the last rule stops so an old
-- review cannot turn it on again. Individual rule IDs pin work already queued.
CREATE TABLE mail_filing_rules(
  connection_id TEXT PRIMARY KEY REFERENCES connections(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  binding TEXT NOT NULL,
  revision TEXT NOT NULL,
  rules TEXT NOT NULL CHECK(json_valid(rules) AND json_type(rules)='array')
) STRICT;
