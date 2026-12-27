-- What a browser held back, with the press that caused it (docs/design/money-in-the-browser.md, rule 3):
-- the press as an id and in words, by which agent, or an empty press for what the page sent by itself.
-- `shape` is the request with numbers, times and random parts taken out, so that a later try of the same
-- thing is known again. Only its shape and a line in words are kept, never what it carried: nothing here
-- can be sent again by itself. `state` is a HeldState: held, let_go, gone or dropped.
CREATE TABLE browser_held(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, profile_id TEXT NOT NULL, tab_id TEXT,
  site TEXT NOT NULL, what TEXT NOT NULL, shape TEXT NOT NULL,
  press TEXT NOT NULL, pressed TEXT, agent_id TEXT, state TEXT NOT NULL, tries INTEGER NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX browser_held_one ON browser_held(profile_id, shape);
CREATE INDEX browser_held_profile ON browser_held(profile_id, state, updated_at);
