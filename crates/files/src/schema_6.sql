-- Shared:/ is deliberately outside the workspace disk tree. A command, snapshot,
-- linked folder, search index or ordinary download must not bypass membership.
CREATE TABLE file_shared_folders(
  workspace_id TEXT NOT NULL, name TEXT NOT NULL, key TEXT NOT NULL,
  revision TEXT NOT NULL, created_at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, key), UNIQUE(workspace_id, name)
) STRICT;

-- Local permissions never travel with the data.
CREATE TABLE file_shared_grants(
  workspace_id TEXT NOT NULL, folder TEXT NOT NULL, agent_id TEXT NOT NULL,
  access TEXT NOT NULL CHECK(access IN ('read','write')),
  PRIMARY KEY(workspace_id, folder, agent_id)
) STRICT;

-- Small, versioned files. Keep bytes beside their metadata so the grant,
-- version check and write share one transaction and no disk alias exists.
CREATE TABLE file_shared_versions(
  workspace_id TEXT NOT NULL, folder TEXT NOT NULL, key TEXT NOT NULL, id TEXT NOT NULL,
  path TEXT NOT NULL, name TEXT NOT NULL, mime TEXT NOT NULL, sha256 TEXT NOT NULL,
  version INTEGER NOT NULL, by TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  body BLOB NOT NULL CHECK(length(body)<=4194304),
  PRIMARY KEY(workspace_id, folder, key, version), UNIQUE(id, version)
) STRICT;
