-- Shortcuts travel with the table. Schema edits leave them alone, and a link
-- never grants permission or changes the version of the fields.
ALTER TABLE object_types ADD COLUMN agent_links TEXT NOT NULL DEFAULT '{}';
