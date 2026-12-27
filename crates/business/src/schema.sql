-- Object types saved by the owner or a playbook. Built-in types live in code; a saved row with the
-- same name extends one.
CREATE TABLE object_types(
  workspace_id TEXT NOT NULL, name TEXT NOT NULL, def TEXT NOT NULL, version INTEGER NOT NULL, origin TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(workspace_id, name)
) STRICT;
CREATE TABLE object_type_versions(
  workspace_id TEXT NOT NULL, name TEXT NOT NULL, version INTEGER NOT NULL, def TEXT NOT NULL, actor TEXT NOT NULL,
  at INTEGER NOT NULL, PRIMARY KEY(workspace_id, name, version)
) STRICT;

-- `seq` is the stable rowid the search index points at.
CREATE TABLE objects(
  seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, workspace_id TEXT NOT NULL, type TEXT NOT NULL, title TEXT NOT NULL,
  fields TEXT NOT NULL, state TEXT, version INTEGER NOT NULL, origin TEXT, lineage TEXT NOT NULL,
  archived_at INTEGER, merged_into TEXT, project_key TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
-- Read-only copies of other modules' records, keyed by that module's own id.
CREATE UNIQUE INDEX objects_projected ON objects(workspace_id, type, project_key) WHERE project_key IS NOT NULL;
CREATE INDEX objects_type ON objects(workspace_id, type, created_at);
CREATE INDEX objects_state ON objects(workspace_id, type, state);
CREATE INDEX objects_updated ON objects(workspace_id, type, updated_at);

CREATE TABLE object_links(
  workspace_id TEXT NOT NULL, from_id TEXT NOT NULL, rel TEXT NOT NULL, to_id TEXT NOT NULL, created_at INTEGER NOT NULL,
  PRIMARY KEY(from_id, rel, to_id)
) STRICT;
CREATE INDEX object_links_to ON object_links(to_id, rel);

CREATE TABLE object_changes(
  id INTEGER PRIMARY KEY AUTOINCREMENT, object_id TEXT NOT NULL, workspace_id TEXT NOT NULL, version INTEGER NOT NULL,
  kind TEXT NOT NULL, changes TEXT NOT NULL, source TEXT, actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX object_changes_obj ON object_changes(object_id, id);

CREATE VIRTUAL TABLE objects_fts USING fts5(title, body, tokenize='unicode61 remove_diacritics 2');

-- One counter per document series and financial year. Numbers are taken in the same transaction as
-- the issue and never handed out twice.
CREATE TABLE money_series(
  workspace_id TEXT NOT NULL, series TEXT NOT NULL, period TEXT NOT NULL, last INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, series, period)
) STRICT;

CREATE TABLE bank_lines(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, digest TEXT NOT NULL, on_date TEXT NOT NULL, amount_minor INTEGER NOT NULL,
  currency TEXT NOT NULL, description TEXT NOT NULL, reference TEXT, state TEXT NOT NULL, payment_id TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(workspace_id, digest)
) STRICT;

-- Keyed hashes of addresses that must never be contacted or re-added (opt-outs of forgotten people).
CREATE TABLE suppressions(
  workspace_id TEXT NOT NULL, hash TEXT NOT NULL, kind TEXT NOT NULL, reason TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, hash)
) STRICT;

CREATE TABLE insights(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL, fingerprint TEXT NOT NULL,
  title TEXT NOT NULL, body TEXT NOT NULL, severity TEXT NOT NULL, evidence TEXT NOT NULL, suggestion TEXT,
  reasoning TEXT, state TEXT NOT NULL, result TEXT, seen_count INTEGER NOT NULL, last_seen_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX insights_once ON insights(workspace_id, key, fingerprint);
CREATE INDEX insights_state ON insights(workspace_id, state, updated_at);

-- Inbound and outbound times per conversation thread, from `inbox` events, for unanswered customers.
CREATE TABLE insight_threads(
  thread_id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, about TEXT, last_in INTEGER, last_out INTEGER, title TEXT
) STRICT;
