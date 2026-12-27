-- Messages the service sends first: what is due, when it may go, and what became of it. One row per
-- real-world message, so nothing goes out twice and one person hears from us once a day.
CREATE TABLE careers_notices(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, candidate_id TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL,
  vars TEXT NOT NULL DEFAULT '{}', by TEXT NOT NULL, state TEXT NOT NULL,
  -- 0 when it answers somebody who is writing to us now.
  proactive INTEGER NOT NULL DEFAULT 1, send_at INTEGER NOT NULL,
  -- The job that is sending it now.
  batch TEXT, message_id TEXT, approval_id TEXT, template TEXT, problem TEXT, sent_at INTEGER,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_notices_key ON careers_notices(workspace_id, key);
CREATE INDEX careers_notices_candidate ON careers_notices(candidate_id, state);
CREATE INDEX careers_notices_due ON careers_notices(workspace_id, state, send_at);
CREATE INDEX careers_notices_message ON careers_notices(workspace_id, message_id);
-- When they last wrote to us: WhatsApp lets us answer freely for a day after that.
ALTER TABLE careers_candidates ADD COLUMN last_wrote_at INTEGER;

-- Somebody who wrote from a number nobody here has. Shown as N1, N2: the number stays in the inbox.
CREATE TABLE careers_strangers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, label TEXT NOT NULL, thread_id TEXT NOT NULL, channel TEXT NOT NULL,
  state TEXT NOT NULL, messages INTEGER NOT NULL DEFAULT 1, topics TEXT NOT NULL DEFAULT '[]',
  candidate_id TEXT, settled_by TEXT, last_at INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_strangers_thread ON careers_strangers(workspace_id, thread_id);

-- A reply that could be about several candidates, with the roles it could be about. It is open while
-- its flag is.
CREATE TABLE careers_unplaced(
  workspace_id TEXT NOT NULL, message_id TEXT NOT NULL, thread_id TEXT NOT NULL, opportunities TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, message_id)) STRICT;

-- Every paid look for somebody to write to. An outage is kept as an outage, never as "nobody".
CREATE TABLE careers_lookups(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, domain TEXT NOT NULL, query TEXT NOT NULL, provider TEXT NOT NULL,
  outcome TEXT NOT NULL, found TEXT NOT NULL DEFAULT '[]', problem TEXT, at INTEGER NOT NULL) STRICT;
CREATE INDEX careers_lookups_query ON careers_lookups(workspace_id, domain, query, at);

-- Which way of opening an email was used, so the ways can be compared.
ALTER TABLE careers_outreach ADD COLUMN style TEXT;

-- The rules agents work by. Saving makes a new version; a run works by the version it read.
CREATE TABLE careers_policies(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, version INTEGER NOT NULL, text TEXT NOT NULL, saved_by TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
CREATE UNIQUE INDEX careers_policies_version ON careers_policies(workspace_id, version);
CREATE TABLE careers_policy_reads(
  workspace_id TEXT NOT NULL, run_id TEXT NOT NULL, version INTEGER NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, run_id)) STRICT;
