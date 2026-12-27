-- Every change to a message that has not left is a new revision, also when it is changed back. What
-- others agreed to is tied to the revision, and only what was said after it was written counts.
ALTER TABLE outreach_steps ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;
ALTER TABLE outreach_steps ADD COLUMN revised_at INTEGER NOT NULL DEFAULT 0;
UPDATE outreach_steps SET revised_at = updated_at;
