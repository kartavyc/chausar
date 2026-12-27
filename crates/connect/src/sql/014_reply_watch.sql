-- An optional workspace reminder belongs to the exact message we are waiting on.
-- The existing thread machine owns the lifecycle. No job or send is created.
ALTER TABLE inbox_threads ADD COLUMN waiting_on TEXT;
ALTER TABLE inbox_threads ADD COLUMN remind_at INTEGER;
UPDATE inbox_threads AS t SET waiting_on=(
  SELECT m.id FROM inbox_messages m JOIN inbox_outbox o ON o.id=m.id
  WHERE m.thread_id=t.id AND o.state IN ('sent','delivered','read')
  ORDER BY m.sent_at DESC,m.rowid DESC LIMIT 1
) WHERE t.state='waiting';
CREATE INDEX inbox_reminders ON inbox_threads(workspace_id,remind_at) WHERE remind_at IS NOT NULL;
ALTER TABLE inbox_followups ADD COLUMN waiting_on TEXT;
