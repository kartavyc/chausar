-- Assets: one row per distinct piece of media in a workspace. Bytes live in the content store,
-- addressed by sha256, so duplicates are found by hash and stored once.
CREATE TABLE content_assets(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, mime TEXT NOT NULL,
  size INTEGER NOT NULL, sha256 TEXT NOT NULL, file_id TEXT, width INTEGER, height INTEGER, duration_ms INTEGER,
  tags TEXT NOT NULL, rights TEXT NOT NULL, provenance TEXT NOT NULL, meta TEXT NOT NULL, state TEXT NOT NULL,
  by TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX content_assets_ws ON content_assets(workspace_id, created_at);
CREATE INDEX content_assets_hash ON content_assets(workspace_id, sha256);

CREATE TABLE content_collections(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, description TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE TABLE content_collection_items(
  collection_id TEXT NOT NULL REFERENCES content_collections(id) ON DELETE CASCADE, asset_id TEXT NOT NULL,
  position INTEGER NOT NULL, PRIMARY KEY(collection_id, asset_id)
) STRICT;

-- Where each asset is used, rebuilt whenever a project is saved.
CREATE TABLE content_usage(
  asset_id TEXT NOT NULL, project_id TEXT NOT NULL, workspace_id TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(asset_id, project_id)
) STRICT;

CREATE TABLE content_brands(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL, version INTEGER NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;

-- Every editable document (image edit, design, video, campaign, walkthrough) with full history.
CREATE TABLE content_projects(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL,
  version INTEGER NOT NULL, state TEXT NOT NULL, brand_id TEXT, parent_id TEXT, by TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX content_projects_ws ON content_projects(workspace_id, updated_at);
CREATE INDEX content_projects_parent ON content_projects(parent_id);
CREATE TABLE content_project_versions(
  project_id TEXT NOT NULL REFERENCES content_projects(id) ON DELETE CASCADE, version INTEGER NOT NULL,
  title TEXT NOT NULL, body TEXT NOT NULL, note TEXT, by TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(project_id, version)
) STRICT;

CREATE TABLE content_renders(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, project_id TEXT NOT NULL, project_version INTEGER NOT NULL,
  format TEXT NOT NULL, preset TEXT, variant TEXT, state TEXT NOT NULL, progress INTEGER NOT NULL, job_id TEXT,
  asset_id TEXT, error TEXT, info TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX content_renders_project ON content_renders(project_id, created_at);

CREATE TABLE content_generations(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL,
  prompt TEXT NOT NULL, input TEXT NOT NULL, quote TEXT NOT NULL, state TEXT NOT NULL, provider_job_id TEXT,
  receipt_id TEXT, job_id TEXT, asset_ids TEXT NOT NULL, error TEXT, by TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX content_generations_ws ON content_generations(workspace_id, created_at);

-- Local tools and models Chausar fetched with the owner's agreement.
CREATE TABLE content_tools(
  name TEXT PRIMARY KEY, path TEXT NOT NULL, version TEXT, sha256 TEXT, licence TEXT NOT NULL, source TEXT NOT NULL,
  agreed_by TEXT NOT NULL, installed_at INTEGER NOT NULL
) STRICT;
