-- One chat card for one wait on a routine. Where the routine reports is not copied or changed.
CREATE TABLE routine_wakes(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  wait_id TEXT NOT NULL REFERENCES run_waits(id) ON DELETE CASCADE,
  routine_id TEXT NOT NULL, occurrence_id TEXT,
  -- Where the routine's history stood when the wait began.
  mark INTEGER NOT NULL, created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX routine_wakes_routine ON routine_wakes(routine_id);
CREATE INDEX routine_wakes_occurrence ON routine_wakes(occurrence_id) WHERE occurrence_id IS NOT NULL;
CREATE INDEX routine_wakes_run ON routine_wakes(run_id);
