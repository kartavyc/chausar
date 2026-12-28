-- Chat colours follow the member's continuous grant in this workspace.
CREATE TABLE chat_colours (
  workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  reader TEXT NOT NULL,
  colour TEXT CHECK (colour IS NULL OR colour GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]'),
  revision TEXT NOT NULL,
  PRIMARY KEY (workspace_id, reader)
) STRICT;
