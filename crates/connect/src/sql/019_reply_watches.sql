-- Keep only local references and a digest of the original send. The deadline
-- remains a Home reminder until explicitly removed, even if sync was late.
CREATE TABLE inbox_reply_watches(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  thread_id TEXT NOT NULL REFERENCES inbox_threads(id) ON DELETE CASCADE,
  message_id TEXT NOT NULL, binding TEXT NOT NULL, kind TEXT NOT NULL,
  deadline INTEGER NOT NULL, state TEXT NOT NULL, matched_id TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX inbox_watch_current ON inbox_reply_watches(thread_id)
  WHERE state IN ('watching','due','changed');
CREATE INDEX inbox_watch_history ON inbox_reply_watches(thread_id,created_at DESC);
