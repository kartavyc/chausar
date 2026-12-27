ALTER TABLE computer_machines ADD COLUMN recovery_work TEXT CHECK(recovery_work IS NULL OR
  (state IN ('starting','stopping') AND json_valid(recovery_work)));

CREATE TABLE computer_machine_recovery_reviews(
  machine_id TEXT PRIMARY KEY REFERENCES computer_machines(id) ON DELETE CASCADE,
  review_id TEXT NOT NULL UNIQUE,
  expires_at INTEGER NOT NULL,
  details TEXT NOT NULL CHECK(json_valid(details))
) STRICT;
