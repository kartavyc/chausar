-- Definitions are stored once by content; versions and runs point at them, so a run can never be
-- changed by a later edit.
CREATE TABLE workflow_definitions(hash TEXT PRIMARY KEY, body TEXT NOT NULL, created_at INTEGER NOT NULL) STRICT;

CREATE TABLE workflows(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, title TEXT NOT NULL, description TEXT NOT NULL, folder TEXT,
  state TEXT NOT NULL, version INTEGER NOT NULL, live_version INTEGER, revision INTEGER NOT NULL, origin TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX workflows_ws ON workflows(workspace_id, state);
CREATE TABLE workflow_versions(
  workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE, version INTEGER NOT NULL, hash TEXT NOT NULL REFERENCES workflow_definitions(hash),
  note TEXT, by TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(workflow_id, version)
) STRICT;

CREATE TABLE workflow_runs(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, workflow_id TEXT, routine_id TEXT, version INTEGER, hash TEXT NOT NULL REFERENCES workflow_definitions(hash),
  title TEXT NOT NULL, state TEXT NOT NULL, mode TEXT NOT NULL, cause TEXT NOT NULL, trigger_node TEXT, input TEXT NOT NULL, options TEXT NOT NULL,
  parent_step_id TEXT, root_run_id TEXT NOT NULL, depth INTEGER NOT NULL, output TEXT, error TEXT,
  started_at INTEGER, finished_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX workflow_runs_recent ON workflow_runs(workspace_id, created_at);
CREATE INDEX workflow_runs_of ON workflow_runs(workflow_id, state, created_at) WHERE workflow_id IS NOT NULL;
CREATE INDEX workflow_runs_routine ON workflow_runs(routine_id, created_at) WHERE routine_id IS NOT NULL;
CREATE INDEX workflow_runs_parent ON workflow_runs(parent_step_id) WHERE parent_step_id IS NOT NULL;

-- The journal. `iter` is '' outside loops and 'loop:3' or 'outer:3/inner:0' inside. The unique key
-- is what makes a step happen at most once per round.
CREATE TABLE workflow_steps(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  node_id TEXT NOT NULL, iter TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, inline INTEGER NOT NULL,
  attempt INTEGER NOT NULL, turn INTEGER NOT NULL, input TEXT, output TEXT, ports TEXT NOT NULL, error TEXT,
  wait TEXT, wait_kind TEXT, wait_key TEXT, wait_until INTEGER, progress TEXT, preview TEXT, resume TEXT, job_id TEXT, pinned INTEGER NOT NULL, cost_micros INTEGER,
  started_at INTEGER, finished_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(run_id, node_id, iter)
) STRICT;
CREATE INDEX workflow_steps_scope ON workflow_steps(run_id, iter);
CREATE INDEX workflow_steps_state ON workflow_steps(run_id, state);
CREATE INDEX workflow_steps_wait ON workflow_steps(wait_key) WHERE wait_key IS NOT NULL;
CREATE INDEX workflow_steps_question ON workflow_steps(workspace_id, wait_kind) WHERE state='waiting';
-- One round of a loop. `finished_at` is set once, which is what keeps a round from being counted twice.
CREATE TABLE workflow_rounds(
  step_id TEXT NOT NULL REFERENCES workflow_steps(id) ON DELETE CASCADE, n INTEGER NOT NULL, result TEXT, error TEXT,
  started_at INTEGER NOT NULL, finished_at INTEGER, PRIMARY KEY(step_id, n)
) STRICT;

-- What currently sets live workflows off. Rebuilt on publish; gone on pause.
CREATE TABLE workflow_triggers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE, node_id TEXT NOT NULL,
  on_kind TEXT NOT NULL, topic TEXT, config TEXT NOT NULL, enabled INTEGER NOT NULL, anchor INTEGER NOT NULL, next_at INTEGER, last_at INTEGER,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(workflow_id, node_id)
) STRICT;
CREATE INDEX workflow_triggers_topic ON workflow_triggers(topic, enabled) WHERE topic IS NOT NULL;
-- One row per occurrence that was acted on, so the same event, time or delivery never starts two runs.
CREATE TABLE workflow_fires(trigger_id TEXT NOT NULL, key TEXT NOT NULL, run_id TEXT, note TEXT, at INTEGER NOT NULL, PRIMARY KEY(trigger_id, key)) STRICT;
CREATE INDEX workflow_fires_at ON workflow_fires(at);

-- Names only. The secret itself is in the vault, and is sent to this host and no other.
CREATE TABLE web_secrets(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, host TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  UNIQUE(workspace_id, name)
) STRICT;

CREATE TABLE workflow_tests(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE, title TEXT NOT NULL,
  body TEXT NOT NULL, last TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX workflow_tests_of ON workflow_tests(workflow_id);

CREATE TABLE routines(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, title TEXT NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL, anchor INTEGER NOT NULL,
  next_at INTEGER, failures INTEGER NOT NULL, seen TEXT, origin TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX routines_ws ON routines(workspace_id, state);
-- Every time it came round, including the times there was nothing to do.
CREATE TABLE routine_log(
  id INTEGER PRIMARY KEY AUTOINCREMENT, routine_id TEXT NOT NULL REFERENCES routines(id) ON DELETE CASCADE, due_at INTEGER NOT NULL, at INTEGER NOT NULL,
  outcome TEXT NOT NULL, source TEXT NOT NULL, run_id TEXT, note TEXT
) STRICT;
CREATE INDEX routine_log_of ON routine_log(routine_id, id);
CREATE INDEX routine_log_run ON routine_log(run_id) WHERE run_id IS NOT NULL;
