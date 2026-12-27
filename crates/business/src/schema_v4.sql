-- Layouts of client files: how one kind of file becomes records. One row per version; a version is
-- proposed by anyone and used only after a person confirmed it. Column names and rules, never rows.
CREATE TABLE objects_layouts(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, client_id TEXT, version INTEGER NOT NULL,
  type TEXT NOT NULL, spec TEXT NOT NULL, hash TEXT NOT NULL, state TEXT NOT NULL, proposed_by TEXT NOT NULL,
  confirmed_by TEXT, confirmed_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX objects_layouts_version ON objects_layouts(workspace_id, name, ifnull(client_id, ''), version);

-- A client's file read with a layout. Its records are proposed here, line by line, and count only
-- when a person accepts them. The same file again is known by its sha256.
CREATE TABLE objects_imports(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, layout_id TEXT NOT NULL REFERENCES objects_layouts(id),
  client_id TEXT, type TEXT NOT NULL, sha256 TEXT NOT NULL, filename TEXT, file_id TEXT, format TEXT NOT NULL,
  rows INTEGER NOT NULL, lines INTEGER NOT NULL, creates INTEGER NOT NULL, updates INTEGER NOT NULL,
  skipped INTEGER NOT NULL, notes TEXT NOT NULL, digest TEXT NOT NULL, state TEXT NOT NULL,
  proposed_by TEXT NOT NULL, decided_by TEXT, decided_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX objects_imports_sha ON objects_imports(workspace_id, sha256);
CREATE INDEX objects_imports_state ON objects_imports(workspace_id, state, created_at);

-- One proposed record: the rows of the file it comes from, their cells as they are, the fields they
-- become, the record it would update, and once accepted the record it became.
CREATE TABLE objects_import_lines(
  import_id TEXT NOT NULL REFERENCES objects_imports(id) ON DELETE CASCADE, workspace_id TEXT NOT NULL,
  n INTEGER NOT NULL, rows TEXT NOT NULL, cells TEXT NOT NULL, fields TEXT NOT NULL, key TEXT,
  existing TEXT, record_id TEXT, PRIMARY KEY(import_id, n)
) STRICT;
