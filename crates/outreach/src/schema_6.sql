-- A mailbox the owner said belongs to one client may only carry messages about that client. This is
-- the client the sender was checked against when the sequence was made, so that a change of whose it
-- is can be seen later, when the message is due.
ALTER TABLE outreach_sequences ADD COLUMN client_type TEXT;
ALTER TABLE outreach_sequences ADD COLUMN client_id TEXT;
