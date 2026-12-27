-- A service-local review queue. Only published copies join the catalogue. Retired
-- versions keep their decision history but release the files, including rejected work.
CREATE TABLE market_submissions (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    kind TEXT NOT NULL,
    package_id TEXT NOT NULL,
    title TEXT NOT NULL,
    version TEXT NOT NULL,
    changes TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    state TEXT NOT NULL,
    decision TEXT,
    files TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX market_shared_release ON market_submissions(source, state)
    WHERE state IN ('pending', 'published');
CREATE INDEX market_review_by_workspace ON market_submissions(workspace_id, created_at);
CREATE INDEX market_review_by_state ON market_submissions(state);
