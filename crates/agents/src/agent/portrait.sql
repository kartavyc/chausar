-- A still, metadata-free 96 by 96 square. Keep the pixels out of every
-- profile read and bundle. Only a complete workspace move carries them.
CREATE TABLE agent_portraits (
  agent_id TEXT PRIMARY KEY REFERENCES agents(id) ON DELETE CASCADE,
  revision TEXT NOT NULL CHECK(length(revision)=32 AND revision NOT GLOB '*[^0-9a-f]*'),
  rgba TEXT NOT NULL CHECK(length(rgba)=73728 AND rgba NOT GLOB '*[^0-9a-f]*')
) STRICT;
