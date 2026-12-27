-- A verified identity has no workspace, role or device credential.
CREATE TABLE email_accounts(
  id TEXT PRIMARY KEY, email TEXT UNIQUE NOT NULL, created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE account_sessions(
  device TEXT PRIMARY KEY, account_id TEXT NOT NULL REFERENCES email_accounts(id),
  started_at INTEGER NOT NULL, expires_at INTEGER NOT NULL
) STRICT;

-- One hour of rate history. No email, code or Turnstile response in this table.
CREATE TABLE account_requests(
  id TEXT PRIMARY KEY, workspace_id TEXT CHECK(workspace_id IS NULL),
  device TEXT NOT NULL, mailbox BLOB NOT NULL, proof BLOB NOT NULL UNIQUE,
  verifier BLOB NOT NULL, new_address INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
