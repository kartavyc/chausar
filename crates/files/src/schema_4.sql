-- A file that is not to be sent as it is: a draft that is not finished (and what it still lacks), or one
-- withheld for a reason. Set by whoever made the file (the money module for an invoice's paper), read by
-- whatever would send it. Files does not know why.
ALTER TABLE files ADD COLUMN draft INTEGER NOT NULL DEFAULT 0;
ALTER TABLE files ADD COLUMN missing TEXT;
ALTER TABLE files ADD COLUMN withheld TEXT;
