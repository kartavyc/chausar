-- One pointer per website. Replacing or taking it down changes revision so that
-- an older review cannot put it back. Only the owner can fetch the sealed URL.
CREATE TABLE sites_publications(
  site_id TEXT PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL, revision TEXT NOT NULL,
  version_id TEXT NOT NULL REFERENCES sites_versions(id) ON DELETE CASCADE,
  content TEXT NOT NULL, token_hash TEXT UNIQUE, published_at INTEGER NOT NULL
) STRICT;
CREATE INDEX sites_publications_ws ON sites_publications(workspace_id);
