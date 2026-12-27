CREATE TABLE audit_forwarding (
  singleton INTEGER PRIMARY KEY CHECK(singleton=1),
  stream_id TEXT NOT NULL,
  lineage TEXT NOT NULL,
  cursor INTEGER NOT NULL,
  settled_through INTEGER NOT NULL,
  settle_at INTEGER NOT NULL,
  failures INTEGER NOT NULL DEFAULT 0,
  retry_at INTEGER,
  uncertain_receipt TEXT
) STRICT;
