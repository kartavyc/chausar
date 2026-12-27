-- Money in the browser, second version (docs/design/money-in-the-browser.md, rule 1): a browser is for
-- looking or it is signed in, as a whole. A profile where any account was noted before counts as
-- signed in everywhere from now on; what is noted for one site after this is only an address that
-- carried a ticket in a browser for looking.
INSERT OR IGNORE INTO browser_sites(profile_id,workspace_id,site,account_at,updated_at)
  SELECT profile_id, workspace_id, '*', min(account_at), max(updated_at) FROM browser_sites
  WHERE account_at IS NOT NULL GROUP BY profile_id, workspace_id;
