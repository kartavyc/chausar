-- A person's yes that a record belongs to the client it holds now, after an agent or workflow
-- moved it. `version` is the record's newest change when they said yes: any later change of the
-- client field is not covered and needs a new yes.
CREATE TABLE record_confirmations (
  workspace_id TEXT NOT NULL,
  record_id TEXT NOT NULL,
  client_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  by_actor TEXT NOT NULL,
  at INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, record_id)
);

-- A send that was refused because the record was moved by an agent or workflow. It stays here until
-- a person settles the record (or the record is put back), so it can be shown where the owner looks.
CREATE TABLE moved_refusals (
  workspace_id TEXT NOT NULL,
  record_id TEXT NOT NULL,
  client_id TEXT NOT NULL,
  connection_id TEXT NOT NULL,
  by_actor TEXT NOT NULL,
  at INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, record_id, client_id)
);
