CREATE TABLE workspaces(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, kind TEXT NOT NULL, currency TEXT NOT NULL,
  timezone TEXT NOT NULL, language TEXT NOT NULL, icon TEXT, color TEXT, state TEXT NOT NULL, settings TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE events(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, workspace_id TEXT, topic TEXT NOT NULL, kind TEXT NOT NULL,
  entity_id TEXT NOT NULL, data TEXT NOT NULL, actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX events_entity ON events(entity_id, seq);
CREATE INDEX events_ws ON events(workspace_id, seq);
CREATE TABLE event_cursors(name TEXT PRIMARY KEY, seq INTEGER NOT NULL) STRICT;

CREATE TABLE transitions(
  id INTEGER PRIMARY KEY AUTOINCREMENT, machine TEXT NOT NULL, entity_id TEXT NOT NULL, workspace_id TEXT,
  from_state TEXT NOT NULL, event TEXT NOT NULL, to_state TEXT NOT NULL, reason TEXT, actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX transitions_entity ON transitions(entity_id, id);

CREATE TABLE jobs(
  id TEXT PRIMARY KEY, workspace_id TEXT, kind TEXT NOT NULL, payload TEXT NOT NULL, state TEXT NOT NULL,
  priority INTEGER NOT NULL, run_at INTEGER NOT NULL, attempts INTEGER NOT NULL, max_attempts INTEGER NOT NULL,
  dedupe TEXT, lane TEXT, wait_for TEXT, lease_owner TEXT, lease_until INTEGER, result TEXT, error TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX jobs_due ON jobs(state, run_at);
CREATE INDEX jobs_lane ON jobs(lane, state) WHERE lane IS NOT NULL;
CREATE INDEX jobs_wait ON jobs(wait_for) WHERE wait_for IS NOT NULL;
CREATE UNIQUE INDEX jobs_dedupe ON jobs(dedupe) WHERE dedupe IS NOT NULL AND state IN ('queued','running','waiting');
CREATE TABLE job_steps(job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE, name TEXT NOT NULL, output TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(job_id, name)) STRICT;

CREATE TABLE receipts(
  id TEXT PRIMARY KEY, workspace_id TEXT, tool TEXT NOT NULL, key TEXT NOT NULL, summary TEXT NOT NULL, request TEXT NOT NULL,
  state TEXT NOT NULL, response TEXT, error TEXT, attempts INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX receipts_key ON receipts(coalesce(workspace_id,''), key);
CREATE INDEX receipts_state ON receipts(state);

CREATE TABLE approvals(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, tool TEXT NOT NULL, title TEXT NOT NULL, summary TEXT NOT NULL, effect TEXT NOT NULL,
  input TEXT NOT NULL, facts TEXT NOT NULL, because TEXT NOT NULL, actor TEXT NOT NULL, digest TEXT NOT NULL, state TEXT NOT NULL,
  answer_note TEXT, result TEXT, expires_at INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX approvals_state ON approvals(state, workspace_id);
CREATE UNIQUE INDEX approvals_once ON approvals(digest) WHERE state='pending';

CREATE TABLE policies(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, title TEXT NOT NULL, rule TEXT NOT NULL, scope TEXT NOT NULL, limits TEXT NOT NULL,
  enabled INTEGER NOT NULL, origin TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX policies_ws ON policies(workspace_id);
CREATE TABLE policy_uses(policy_id TEXT NOT NULL, at INTEGER NOT NULL, amount_minor INTEGER, currency TEXT) STRICT;
CREATE INDEX policy_uses_at ON policy_uses(policy_id, at);
CREATE TABLE decisions(
  id INTEGER PRIMARY KEY AUTOINCREMENT, workspace_id TEXT NOT NULL, actor TEXT NOT NULL, tool TEXT NOT NULL, effect TEXT NOT NULL,
  rule TEXT NOT NULL, policy_id TEXT, because TEXT NOT NULL, summary TEXT, at INTEGER NOT NULL
) STRICT;

CREATE TABLE secrets(name TEXT PRIMARY KEY, sealed BLOB NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL) STRICT;
