CREATE TABLE personal_follow_up_decisions (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    reader TEXT NOT NULL,
    ref TEXT NOT NULL,
    source TEXT NOT NULL,
    topic TEXT NOT NULL CHECK (topic IN ('pinned','unread','reply','meeting')),
    item_at INTEGER NOT NULL,
    decided_at INTEGER NOT NULL,
    until INTEGER
) STRICT;
CREATE INDEX personal_follow_up_history ON personal_follow_up_decisions(workspace_id, reader, decided_at DESC, id DESC);
CREATE INDEX personal_follow_up_latest ON personal_follow_up_decisions(workspace_id, reader, ref, decided_at DESC, id DESC);
