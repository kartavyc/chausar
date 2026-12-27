-- Addresses Chausar really saw (search results, links on fetched pages, the owner's words,
-- messages and records), as hashes, kept 30 days.
CREATE TABLE net_seen(
  workspace_id TEXT NOT NULL, hash TEXT NOT NULL, seen_at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, hash)
) STRICT, WITHOUT ROWID;
CREATE INDEX net_seen_age ON net_seen(seen_at);
-- New addresses that were opened, per site, to notice data cut into many short calls.
CREATE TABLE net_unseen(
  workspace_id TEXT NOT NULL, site TEXT NOT NULL, hash TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(workspace_id, site, hash)
) STRICT, WITHOUT ROWID;
CREATE INDEX net_unseen_age ON net_unseen(at);
