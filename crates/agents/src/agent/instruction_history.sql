-- Local to this engine. Keep former instructions out of profiles, bundles and events.
CREATE TABLE agent_instruction_versions (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  instructions TEXT NOT NULL CHECK(length(CAST(instructions AS BLOB)) <= 65536),
  created_at INTEGER NOT NULL,
  restored INTEGER NOT NULL CHECK(restored IN (0,1))
) STRICT;
CREATE INDEX agent_instruction_order ON agent_instruction_versions(agent_id, seq DESC);
