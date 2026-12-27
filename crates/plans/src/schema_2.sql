-- The chosen way worked out, every version of it, and what waits for the person's yes.
CREATE TABLE plans(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, version INTEGER NOT NULL, title TEXT NOT NULL,
  option_id TEXT, conversation_id TEXT, started_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX plans_ws ON plans(workspace_id, updated_at);
CREATE TABLE plan_versions(
  plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE, version INTEGER NOT NULL, workspace_id TEXT NOT NULL,
  body TEXT NOT NULL, why TEXT NOT NULL, actor TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(plan_id, version)
) STRICT;
-- A change somebody other than the person wants in a plan that is running.
CREATE TABLE plan_changes(
  id TEXT PRIMARY KEY, plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE, workspace_id TEXT NOT NULL,
  state TEXT NOT NULL, body TEXT NOT NULL, why TEXT NOT NULL, actor TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX plan_changes_of ON plan_changes(plan_id, state);
-- What was done towards a goal, in the week that starts on that Monday.
CREATE TABLE plan_progress(
  id TEXT PRIMARY KEY, plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE, workspace_id TEXT NOT NULL,
  week TEXT NOT NULL, goal TEXT NOT NULL, number INTEGER NOT NULL, note TEXT NOT NULL, evidence TEXT,
  actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX plan_progress_of ON plan_progress(plan_id, week);
-- Which text of the adviser's skill a workspace was given, so that one the person changed, switched off
-- or took away is never put back.
CREATE TABLE plan_skill(workspace_id TEXT PRIMARY KEY, print TEXT NOT NULL, at INTEGER NOT NULL) STRICT;
