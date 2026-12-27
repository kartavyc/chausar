-- Every agreement and every refusal, in the order we learnt of it. Rows are never changed or
-- removed, and point at nothing, so they outlive the customer record they were about.
CREATE TABLE consent_records(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, workspace_id TEXT NOT NULL,
  address TEXT, exact_key TEXT, match_key TEXT, about_type TEXT, about_id TEXT,
  purpose TEXT NOT NULL, channel TEXT, granted INTEGER NOT NULL, given_by TEXT NOT NULL,
  source TEXT NOT NULL, text TEXT NOT NULL, version TEXT, at INTEGER NOT NULL, valid_until INTEGER,
  recorded_by TEXT NOT NULL, recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX consent_address ON consent_records(workspace_id, match_key) WHERE match_key IS NOT NULL;
CREATE INDEX consent_about ON consent_records(workspace_id, about_type, about_id) WHERE about_id IS NOT NULL;
CREATE TRIGGER consent_unchanged BEFORE UPDATE ON consent_records BEGIN SELECT RAISE(ABORT, 'consent records are never changed'); END;
CREATE TRIGGER consent_kept BEFORE DELETE ON consent_records BEGIN SELECT RAISE(ABORT, 'consent records are never removed'); END;

CREATE TABLE outreach_suppressions(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, value TEXT NOT NULL, match_key TEXT NOT NULL,
  reason TEXT NOT NULL, source TEXT, added_by TEXT NOT NULL, created_at INTEGER NOT NULL,
  removed_at INTEGER, removed_by TEXT, removed_note TEXT
) STRICT;
CREATE UNIQUE INDEX outreach_suppressions_live ON outreach_suppressions(workspace_id, kind, match_key) WHERE removed_at IS NULL;
CREATE INDEX outreach_suppressions_list ON outreach_suppressions(workspace_id, created_at);

-- Owner's limits and timing as one document; what is absent has its stated default or no limit.
CREATE TABLE outreach_settings(workspace_id TEXT PRIMARY KEY, body TEXT NOT NULL, updated_by TEXT NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE outreach_purposes(workspace_id TEXT NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL, origin TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(workspace_id, name)) STRICT;
CREATE TABLE outreach_rules(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, body TEXT NOT NULL, enabled INTEGER NOT NULL, origin TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
CREATE INDEX outreach_rules_ws ON outreach_rules(workspace_id);
-- Domains never to write to on one customer's behalf. A row with no domains means "asked: none".
CREATE TABLE outreach_exclusions(workspace_id TEXT NOT NULL, about_type TEXT NOT NULL, about_id TEXT NOT NULL, domains TEXT NOT NULL, updated_by TEXT NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(workspace_id, about_type, about_id)) STRICT;

CREATE TABLE outreach_sequences(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL,
  name TEXT, address TEXT NOT NULL, match_key TEXT NOT NULL, domain TEXT, channel TEXT NOT NULL, connection_id TEXT NOT NULL, sender TEXT,
  about_type TEXT, about_id TEXT, first_key TEXT NOT NULL, purpose TEXT NOT NULL, unasked INTEGER NOT NULL, basis TEXT, intents TEXT NOT NULL, ended_by TEXT, approval TEXT NOT NULL,
  stop_on TEXT NOT NULL, timezone TEXT, evidence TEXT NOT NULL, origin TEXT, thread_id TEXT, reason TEXT,
  -- Raised whenever what happens next changes, so a timer set for an older plan does nothing.
  plan INTEGER NOT NULL, job_id TEXT, next_at INTEGER, rev INTEGER NOT NULL,
  created_by TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX outreach_sequences_list ON outreach_sequences(workspace_id, state, updated_at);
CREATE INDEX outreach_sequences_same ON outreach_sequences(workspace_id, first_key, match_key);
CREATE INDEX outreach_sequences_who ON outreach_sequences(workspace_id, match_key);
CREATE INDEX outreach_sequences_thread ON outreach_sequences(thread_id) WHERE thread_id IS NOT NULL;
CREATE INDEX outreach_sequences_about ON outreach_sequences(about_id) WHERE about_id IS NOT NULL;

CREATE TABLE outreach_steps(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, sequence_id TEXT NOT NULL REFERENCES outreach_sequences(id), n INTEGER NOT NULL, state TEXT NOT NULL,
  subject TEXT, text TEXT NOT NULL, after_days INTEGER, working_days INTEGER,
  approved_fingerprint TEXT, approved_by TEXT, approved_via TEXT, approved_at INTEGER, approved_until INTEGER,
  attempt INTEGER NOT NULL, tries INTEGER NOT NULL, sending_at INTEGER, sent_at INTEGER,
  message_id TEXT, external_id TEXT, rfc_message_id TEXT, receipt_id TEXT, problem TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(sequence_id, n)
) STRICT;
CREATE INDEX outreach_steps_state ON outreach_steps(workspace_id, state);
CREATE INDEX outreach_steps_rfc ON outreach_steps(rfc_message_id) WHERE rfc_message_id IS NOT NULL;
CREATE INDEX outreach_steps_message ON outreach_steps(message_id) WHERE message_id IS NOT NULL;

-- One first message per (what it is about, person), ever. The primary key is the guarantee.
CREATE TABLE outreach_firsts(workspace_id TEXT NOT NULL, first_key TEXT NOT NULL, match_key TEXT NOT NULL, sequence_id TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(workspace_id, first_key, match_key)) STRICT;

-- Every message let out, whoever sent it. Limits and the breaker count these.
CREATE TABLE outreach_sends(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, key TEXT NOT NULL, match_key TEXT NOT NULL, domain TEXT, channel TEXT NOT NULL,
  step_id TEXT, at INTEGER NOT NULL, bounced_at INTEGER, complained_at INTEGER, UNIQUE(workspace_id, key)
) STRICT;
CREATE INDEX outreach_sends_at ON outreach_sends(workspace_id, at);
CREATE INDEX outreach_sends_who ON outreach_sends(workspace_id, match_key, at);

CREATE TABLE outreach_breakers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL UNIQUE, state TEXT NOT NULL, reason TEXT, opened_at INTEGER, reset_at INTEGER, reset_by TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;

-- What came back, without the text, which stays in the inbox. `id` is the inbox message, so the
-- same one is never handled twice.
CREATE TABLE outreach_replies(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, thread_id TEXT, channel TEXT NOT NULL,
  address TEXT NOT NULL, match_key TEXT, subject TEXT, data TEXT NOT NULL,
  kind TEXT NOT NULL, why TEXT NOT NULL, sequence_id TEXT, candidates TEXT NOT NULL, reading TEXT,
  received_at INTEGER NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX outreach_replies_state ON outreach_replies(workspace_id, state, received_at);
CREATE INDEX outreach_replies_sequence ON outreach_replies(sequence_id) WHERE sequence_id IS NOT NULL;
