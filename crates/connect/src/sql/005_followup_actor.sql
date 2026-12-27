-- Who set each follow-up: it is sent on their authority, checked again when it is due.
ALTER TABLE inbox_followups ADD COLUMN actor TEXT;
