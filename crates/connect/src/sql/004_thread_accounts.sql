-- A conversation belongs to one account: the same address on two accounts is two threads.
PRAGMA defer_foreign_keys = ON;
CREATE TABLE inbox_threads_new(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, channel TEXT NOT NULL, connection_id TEXT,
  external_thread TEXT NOT NULL, subject TEXT, person_id TEXT, group_chat INTEGER NOT NULL, assigned_agent TEXT,
  state TEXT NOT NULL, last_inbound_at INTEGER, last_message_at INTEGER NOT NULL, unread INTEGER NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO inbox_threads_new SELECT id, workspace_id, channel, connection_id, external_thread, subject, person_id, group_chat,
  assigned_agent, state, last_inbound_at, last_message_at, unread, created_at, updated_at FROM inbox_threads;
DROP TABLE inbox_threads;
ALTER TABLE inbox_threads_new RENAME TO inbox_threads;
CREATE UNIQUE INDEX inbox_threads_account ON inbox_threads(workspace_id, channel, coalesce(connection_id, ''), external_thread);
CREATE INDEX inbox_threads_list ON inbox_threads(workspace_id, state, last_message_at);
