-- Switching a plan on: what the person said yes to, frozen, and everything it made.
CREATE TABLE plan_activations(
  id TEXT PRIMARY KEY, plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE, workspace_id TEXT NOT NULL,
  state TEXT NOT NULL, version INTEGER NOT NULL, steps TEXT NOT NULL, fingerprint TEXT NOT NULL,
  problem TEXT, still_there TEXT NOT NULL DEFAULT '[]', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX plan_activations_of ON plan_activations(plan_id, created_at);
CREATE TABLE plan_made(
  activation_id TEXT NOT NULL REFERENCES plan_activations(id) ON DELETE CASCADE, key TEXT NOT NULL,
  plan_id TEXT NOT NULL, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, made_id TEXT NOT NULL,
  at INTEGER NOT NULL, removed_at INTEGER,
  PRIMARY KEY(activation_id, key)
) STRICT;
CREATE INDEX plan_made_of ON plan_made(plan_id);
