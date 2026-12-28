-- A row proves that an owner request was recorded with its authenticated origin.
-- An empty device list is an unpaired owner. Old messages have no proof.
CREATE TABLE channel_owner_origins(
  message_id TEXT UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
  queue_id TEXT UNIQUE REFERENCES queued_messages(id) ON DELETE CASCADE,
  devices TEXT NOT NULL CHECK(json_type(devices)='array'),
  CHECK((message_id IS NULL) <> (queue_id IS NULL))
) STRICT;
