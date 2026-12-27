-- A message may go only while some records still hold the values they held when it was written.
ALTER TABLE outreach_steps ADD COLUMN only_while TEXT;
