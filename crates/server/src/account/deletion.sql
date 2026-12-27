-- A new login is a new grant even if two logins share the same clock tick.
ALTER TABLE account_sessions ADD COLUMN generation TEXT NOT NULL DEFAULT '';
UPDATE account_sessions SET generation=hex(randomblob(16));

-- Keep the hourly abuse limits independent of codes. No request or account id here.
CREATE TABLE account_rate_limits(
  device TEXT NOT NULL, mailbox BLOB NOT NULL, proof BLOB PRIMARY KEY,
  new_address INTEGER NOT NULL, created_at INTEGER NOT NULL
) STRICT;
INSERT INTO account_rate_limits SELECT device,mailbox,proof,new_address,created_at FROM account_requests;

-- Older challenges have only a shared mailbox tag. Let them finish or expire
-- before deleting an address in that mailbox. New ones have an exact keyed tag.
ALTER TABLE account_requests RENAME TO old_account_requests;
CREATE TABLE account_requests(
  id TEXT PRIMARY KEY, workspace_id TEXT CHECK(workspace_id IS NULL),
  device TEXT NOT NULL, destination BLOB, legacy_mailbox BLOB,
  purpose TEXT NOT NULL CHECK(purpose IN ('login','delete')),
  verifier BLOB NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  CHECK((destination IS NULL) != (legacy_mailbox IS NULL))
) STRICT;
INSERT INTO account_requests(id,device,legacy_mailbox,purpose,verifier,attempts,state,created_at,updated_at)
  SELECT id,device,mailbox,'login',verifier,attempts,state,created_at,updated_at
  FROM old_account_requests WHERE state IN ('sending','open');
DROP TABLE old_account_requests;
