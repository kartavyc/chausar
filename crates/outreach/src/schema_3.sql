-- The person who approved a message, as the kernel knows them: it is sent as them.
ALTER TABLE outreach_steps ADD COLUMN approved_as TEXT;
