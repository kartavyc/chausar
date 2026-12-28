-- An unfinished version change travels with its installation and never replays an unconfirmed call.
CREATE TABLE market_install_changes (
  installation TEXT PRIMARY KEY REFERENCES market_installations(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
  workspace_id TEXT NOT NULL,
  id TEXT NOT NULL,
  body TEXT NOT NULL,
  wrote INTEGER NOT NULL DEFAULT 0 CHECK (wrote IN (0, 1))
) STRICT;
