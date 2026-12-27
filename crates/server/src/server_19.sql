-- WebAuthn public verification material belongs to one account and engine lineage.
CREATE TABLE account_passkeys (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES email_accounts(id) ON DELETE CASCADE,
  lineage TEXT NOT NULL,
  label TEXT NOT NULL,
  credential_id BLOB NOT NULL UNIQUE,
  credential TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX account_passkeys_account ON account_passkeys(account_id, lineage);

-- Revocation also ends a host login made with that credential.
ALTER TABLE account_sessions ADD COLUMN passkey_id TEXT REFERENCES account_passkeys(id) ON DELETE CASCADE;
-- Only a freshly spent mailbox login code can supply this one-use proof.
ALTER TABLE account_sessions ADD COLUMN passkey_email_proof_until INTEGER;
