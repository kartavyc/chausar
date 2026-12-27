-- Private to a reader on this engine. Only source references are stored.
CREATE TABLE conversation_cart_items (
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  reader TEXT NOT NULL,
  message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
  version TEXT NOT NULL,
  part INTEGER NOT NULL CHECK (part >= 0),
  line INTEGER NOT NULL CHECK (line > 0),
  item INTEGER NOT NULL CHECK (item >= 0),
  quantity INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 99),
  PRIMARY KEY (conversation_id, reader, message_id, version, part, line, item)
) STRICT, WITHOUT ROWID;

CREATE INDEX conversation_cart_source ON conversation_cart_items(message_id);

CREATE TRIGGER conversation_cart_source_changed
AFTER UPDATE OF updated_at, state, sender ON messages
WHEN OLD.updated_at <> NEW.updated_at OR OLD.state <> NEW.state OR OLD.sender <> NEW.sender
BEGIN
  DELETE FROM conversation_cart_items WHERE message_id = OLD.id;
END;

CREATE TRIGGER conversation_cart_part_added AFTER INSERT ON message_parts
BEGIN
  DELETE FROM conversation_cart_items WHERE message_id = NEW.message_id;
END;

CREATE TRIGGER conversation_cart_part_changed AFTER UPDATE ON message_parts
WHEN OLD.body <> NEW.body OR OLD.idx <> NEW.idx OR OLD.message_id <> NEW.message_id
BEGIN
  DELETE FROM conversation_cart_items WHERE message_id IN (OLD.message_id, NEW.message_id);
END;

CREATE TRIGGER conversation_cart_part_removed AFTER DELETE ON message_parts
BEGIN
  DELETE FROM conversation_cart_items WHERE message_id = OLD.message_id;
END;
