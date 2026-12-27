CREATE TABLE providers(
  id TEXT PRIMARY KEY, workspace_id TEXT, name TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL,
  -- How to reach one the owner described or moved: address, or command and arguments.
  setup TEXT NOT NULL DEFAULT '{}',
  version TEXT, account TEXT, reason TEXT, fix TEXT,
  models TEXT NOT NULL DEFAULT '[]', capabilities TEXT, limits TEXT NOT NULL DEFAULT '[]',
  -- The owner said it may be used. Nothing is ever sent to a provider without this.
  connected_at INTEGER,
  -- The last time it was seen to work with this account.
  proven_at INTEGER,
  -- The owner switched it off: leave it alone until they connect it again.
  disabled INTEGER NOT NULL DEFAULT 0,
  -- It said the account is out of credit. A check cannot see that, so only a turn that works clears it.
  spent INTEGER NOT NULL DEFAULT 0,
  -- When it was last asked, and when it was last looked for without starting it.
  checked_at INTEGER, glanced_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL) STRICT;
-- Position 0 is the default, the rest is tried in order when it fails. Only the owner fills this.
CREATE TABLE provider_choices(
  position INTEGER PRIMARY KEY, provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
  model TEXT, effort TEXT) STRICT;
CREATE TABLE usage_records(
  run_id TEXT NOT NULL, turn INTEGER NOT NULL, workspace_id TEXT NOT NULL, agent_id TEXT,
  provider_id TEXT NOT NULL, model TEXT,
  -- NULL when the provider does not count them.
  tokens_in INTEGER, tokens_cached INTEGER, tokens_out INTEGER,
  -- NULL when nobody told what it cost.
  cost_micros INTEGER, at INTEGER NOT NULL, PRIMARY KEY(run_id, turn)) STRICT;
CREATE INDEX usage_records_at ON usage_records(at);
CREATE INDEX usage_records_workspace ON usage_records(workspace_id, at);
