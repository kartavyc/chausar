-- Pin the address used by each conversation even when multiple entries for one
-- customer are joined. A legacy thread with several plausible destinations and
-- no evidence must be reviewed, never routed by contact creation order.
ALTER TABLE inbox_threads ADD COLUMN reply_identity TEXT;
UPDATE inbox_threads AS t SET reply_identity=coalesce(
  (SELECT m.identity_id FROM inbox_messages m JOIN inbox_identities i ON i.id=m.identity_id
   WHERE m.thread_id=t.id AND i.person_id=t.person_id AND i.channel=t.channel
   ORDER BY m.received_at,m.rowid LIMIT 1),
  (SELECT CASE WHEN count(*)=1 THEN min(i.id) END FROM inbox_identities i
   WHERE i.person_id=t.person_id AND i.channel=t.channel)
) WHERE t.person_id IS NOT NULL;
ALTER TABLE inbox_followups ADD COLUMN route TEXT;
ALTER TABLE inbox_followups ADD COLUMN send_approval_id TEXT;
