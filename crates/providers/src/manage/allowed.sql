-- Where the owner lets a provider work although it has tools Chausar cannot control.
CREATE TABLE provider_allowed(
  provider_id  TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  allowed_at   INTEGER NOT NULL,
  PRIMARY KEY(provider_id, workspace_id)
) STRICT, WITHOUT ROWID;
