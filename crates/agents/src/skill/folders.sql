-- Local ownership receipts. The approved version remains the source of truth.
-- Reserve a new random directory before writing either provider's files.
CREATE TABLE skill_folders (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    skill_id TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE,
    version_id TEXT NOT NULL REFERENCES skill_versions(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (agent_id, skill_id)
) STRICT;
CREATE INDEX skill_folder_versions ON skill_folders(skill_id);
