-- Older runs may still name the actor in workflow_runs.cause. The schedule at
-- the time cannot be reconstructed reliably from the current routine.
ALTER TABLE routine_log ADD COLUMN provenance TEXT;
ALTER TABLE routine_log ADD COLUMN recovery TEXT;
CREATE INDEX routine_log_due ON routine_log(routine_id, due_at) WHERE source='schedule';
