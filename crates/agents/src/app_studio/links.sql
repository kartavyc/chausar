-- Keep a reference to reviewed file bytes, never the source, reader state or credentials.
-- A closed row retains its generation to invalidate outstanding reviews.
CREATE TABLE app_studio_links(
  workspace_id TEXT NOT NULL, app_id TEXT NOT NULL, metadata_id TEXT NOT NULL,
  generation TEXT NOT NULL, version INTEGER NOT NULL, sha256 TEXT NOT NULL, projection TEXT NOT NULL,
  token_hash TEXT UNIQUE, code_hash TEXT, expires_at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id,app_id)
) STRICT;
