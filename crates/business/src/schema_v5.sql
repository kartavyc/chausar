-- A watch on something Chausar already keeps: a record, a conversation, or a record's date field.
ALTER TABLE watches ADD COLUMN target TEXT;
ALTER TABLE watches ADD COLUMN field TEXT;
