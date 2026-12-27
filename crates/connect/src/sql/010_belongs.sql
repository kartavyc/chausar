-- A connection can belong to one record, usually a client. `orphaned` is set when that record is
-- removed or forgotten: the connection then sends nothing until a person says whose it is.
ALTER TABLE connections ADD COLUMN belongs_type TEXT;
ALTER TABLE connections ADD COLUMN belongs_id TEXT;
ALTER TABLE connections ADD COLUMN belongs_title TEXT;
ALTER TABLE connections ADD COLUMN orphaned INTEGER NOT NULL DEFAULT 0;
CREATE INDEX connections_belongs ON connections(belongs_id);
