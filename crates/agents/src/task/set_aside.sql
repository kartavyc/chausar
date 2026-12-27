-- Placement on the Work board is independent of the task's execution state.
CREATE TABLE task_set_aside(
  id TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  state TEXT NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX tasks_quiet ON tasks(workspace_id,updated_at,id) WHERE state='todo';
CREATE INDEX task_follow_up_parent ON tasks(parent_id) WHERE origin='follow-up';
CREATE INDEX runs_task ON runs(task_id) WHERE task_id IS NOT NULL;
