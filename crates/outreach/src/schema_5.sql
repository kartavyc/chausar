-- A number was saved without its country, in a workspace whose country is not known, and its owner
-- asked to be forgotten. The mark kept for them (a hash) is of the number's own digits, so any full
-- number that ends in them is held. This row only says there is such a mark to look for.
CREATE TABLE outreach_unplaced (
    workspace_id TEXT PRIMARY KEY,
    at           INTEGER NOT NULL
);
