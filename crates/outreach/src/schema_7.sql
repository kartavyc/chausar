-- A message may be timed to the hour (after_hours, or an exact moment), may carry a WhatsApp
-- template, and may say in words what rule gives its time.
ALTER TABLE outreach_steps ADD COLUMN after_hours INTEGER;
ALTER TABLE outreach_steps ADD COLUMN at_ms INTEGER;
ALTER TABLE outreach_steps ADD COLUMN template TEXT;
ALTER TABLE outreach_steps ADD COLUMN timing TEXT;
