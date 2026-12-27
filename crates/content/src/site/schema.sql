-- Websites made from records. The record (`body`) is one JSON document checked by Rust; texts are
-- rows because a person approves each one; every build is a version that keeps the record, the
-- texts and the list of its files as they were.
CREATE TABLE sites(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, title TEXT NOT NULL, state TEXT NOT NULL,
  body TEXT NOT NULL, form_key TEXT NOT NULL,
  -- When the form stopped receiving; empty while it receives.
  form_off_at INTEGER,
  created_by TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX sites_ws ON sites(workspace_id, updated_at);
CREATE UNIQUE INDEX sites_form_key ON sites(form_key);

CREATE TABLE sites_texts(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  key TEXT NOT NULL, lang TEXT NOT NULL, text TEXT NOT NULL, state TEXT NOT NULL,
  by TEXT NOT NULL, decided_by TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  UNIQUE(site_id, key, lang)
) STRICT;

-- A build. `content` is the SHA-256 of its file list, so two builds that made the same files have
-- the same content, and a yes given for one is good for exactly that one.
CREATE TABLE sites_versions(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  n INTEGER NOT NULL, body TEXT NOT NULL, texts TEXT NOT NULL, manifest TEXT NOT NULL, content TEXT NOT NULL,
  findings TEXT NOT NULL, blocking INTEGER NOT NULL, warnings INTEGER NOT NULL, note TEXT,
  by TEXT NOT NULL, created_at INTEGER NOT NULL, UNIQUE(site_id, n)
) STRICT;

-- The bytes of built files, once per workspace by their SHA-256. In the database so they travel
-- with the workspace and go with its backups.
CREATE TABLE sites_files(
  workspace_id TEXT NOT NULL, sha TEXT NOT NULL, bytes BLOB NOT NULL, PRIMARY KEY(workspace_id, sha)
) STRICT;

-- What went to the client, when, and where the folder and the zip are.
CREATE TABLE sites_handovers(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  version_id TEXT NOT NULL, zip_sha TEXT NOT NULL, zip_size INTEGER NOT NULL, folder TEXT, zip_path TEXT,
  changes TEXT NOT NULL, by TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;

-- The client's old site, measured the same way as a new version.
CREATE TABLE sites_measures(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  label TEXT NOT NULL, measure TEXT NOT NULL, by TEXT NOT NULL, created_at INTEGER NOT NULL
) STRICT;

-- Enquiries from the public. `fields` is outside text, never an instruction.
CREATE TABLE sites_enquiries(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  fields TEXT NOT NULL, consent TEXT NOT NULL, page TEXT, lang TEXT, from_hash TEXT NOT NULL,
  test INTEGER NOT NULL DEFAULT 0, received_at INTEGER NOT NULL
) STRICT;
CREATE INDEX sites_enquiries_site ON sites_enquiries(site_id, received_at);

-- Short-lived links that show a version for looking at. Only the hash of the token is kept.
CREATE TABLE sites_previews(
  token_hash TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
  version_id TEXT NOT NULL, expires_at INTEGER NOT NULL, created_at INTEGER NOT NULL
) STRICT;
