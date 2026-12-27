-- Every agent that wrote or changed the words. The owner's rules about any of them hold for it.
ALTER TABLE outreach_sequences ADD COLUMN authors TEXT NOT NULL DEFAULT '[]';
UPDATE outreach_sequences SET authors=json_array(substr(created_by, 7)) WHERE created_by LIKE 'agent:%';
