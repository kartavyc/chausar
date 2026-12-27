CREATE TABLE conversation_reads (
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  device_id TEXT NOT NULL,
  read_upto INTEGER NOT NULL CHECK (read_upto >= 0),
  PRIMARY KEY (conversation_id, device_id)
) STRICT, WITHOUT ROWID;
