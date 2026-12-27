-- Other engines have a lifecycle (answering, not answering, another version, refused), and work can
-- be given to one of them and taken back. Kept under its own name ("servers"), apart from the
-- server module's own steps.

-- A server is the engine's, never a workspace's: workspace_id stays empty. It is there because every
-- lifecycle records its changes the same way.
ALTER TABLE servers ADD COLUMN state TEXT NOT NULL DEFAULT 'answering';
ALTER TABLE servers ADD COLUMN workspace_id TEXT;
ALTER TABLE servers ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
UPDATE servers SET state = CASE WHEN last_error IS NOT NULL THEN 'not_answering' ELSE 'answering' END, updated_at = added_at;

-- A workspace whose work is given to another engine: moved there with a move (`moves`), and taken
-- back by this engine pulling it, since a server can seldom reach a desktop computer.
CREATE TABLE workers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, server_id TEXT NOT NULL REFERENCES servers(id),
  state TEXT NOT NULL, move_id TEXT,
  -- Taking it back: what the owner saw and kept, and the file on its way.
  seen TEXT, keep TEXT, ticket_hash TEXT, file_id TEXT, counts TEXT,
  problem TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX workers_server ON workers(server_id, state);
CREATE INDEX workers_workspace ON workers(workspace_id, state);
