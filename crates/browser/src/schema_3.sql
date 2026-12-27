-- What each site is to the owner in one browser profile: whether an account may be open there,
-- whether an agent put something in there that belongs to somebody, and what the owner said it is
-- for. `*` stands for every site. See docs/design/money-in-the-browser.md.
CREATE TABLE browser_sites(
  profile_id TEXT NOT NULL, workspace_id TEXT NOT NULL, site TEXT NOT NULL,
  account_at INTEGER, typed_at INTEGER, use TEXT, updated_at INTEGER NOT NULL,
  PRIMARY KEY(profile_id, site)
) STRICT;
-- Nobody noted where the owner signed in before this, so an existing profile may be signed in anywhere.
INSERT INTO browser_sites(profile_id,workspace_id,site,account_at,updated_at)
  SELECT id, workspace_id, '*', created_at, updated_at FROM browser_profiles WHERE kind!='system';
