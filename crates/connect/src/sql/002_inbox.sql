-- One row per (source, external id) ever seen: duplicate deliveries stop here.
CREATE TABLE inbox_seen(
  workspace_id TEXT NOT NULL, source TEXT NOT NULL, external_id TEXT NOT NULL, message_id TEXT, at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, source, external_id)
) STRICT;

CREATE TABLE inbox_people(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, object_id TEXT,
  opted_out_at INTEGER, opt_out_note TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX inbox_people_object ON inbox_people(object_id);

CREATE TABLE inbox_identities(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, person_id TEXT NOT NULL REFERENCES inbox_people(id),
  channel TEXT NOT NULL, address TEXT NOT NULL, name TEXT, created_at INTEGER NOT NULL,
  UNIQUE(workspace_id, channel, address)
) STRICT;
CREATE INDEX inbox_identities_person ON inbox_identities(person_id);

CREATE TABLE inbox_threads(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, channel TEXT NOT NULL, connection_id TEXT,
  external_thread TEXT NOT NULL, subject TEXT, person_id TEXT, group_chat INTEGER NOT NULL, assigned_agent TEXT,
  state TEXT NOT NULL, last_inbound_at INTEGER, last_message_at INTEGER NOT NULL, unread INTEGER NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  UNIQUE(workspace_id, channel, external_thread)
) STRICT;
CREATE INDEX inbox_threads_list ON inbox_threads(workspace_id, state, last_message_at);

CREATE TABLE inbox_messages(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, thread_id TEXT NOT NULL REFERENCES inbox_threads(id),
  direction TEXT NOT NULL, author TEXT NOT NULL, identity_id TEXT, text TEXT NOT NULL, subject TEXT,
  attachments TEXT NOT NULL, external_id TEXT, sent_at INTEGER NOT NULL, received_at INTEGER NOT NULL, meta TEXT NOT NULL
) STRICT;
CREATE INDEX inbox_messages_thread ON inbox_messages(thread_id, sent_at);
CREATE INDEX inbox_messages_external ON inbox_messages(workspace_id, external_id);

-- Delivery of what we send. Same id as the message.
CREATE TABLE inbox_outbox(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, thread_id TEXT NOT NULL, state TEXT NOT NULL, key TEXT NOT NULL,
  receipt_id TEXT, error TEXT, scheduled_for INTEGER, template TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX inbox_outbox_key ON inbox_outbox(workspace_id, key);

CREATE TABLE inbox_followups(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, thread_id TEXT NOT NULL, text TEXT NOT NULL, due_at INTEGER NOT NULL,
  state TEXT NOT NULL, note TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX inbox_followups_thread ON inbox_followups(thread_id, state);

CREATE TABLE inbox_settings(
  workspace_id TEXT PRIMARY KEY, quiet_from INTEGER, quiet_to INTEGER, active_minutes INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
