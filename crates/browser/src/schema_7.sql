-- Preferences never grant access. Keep a forgotten profile's ID so the agent cannot
-- silently fall back to a different sign-in. It holds no account details.
CREATE TABLE browser_agent_defaults(
  workspace_id TEXT NOT NULL,
  agent_id TEXT NOT NULL,
  choice TEXT NOT NULL,
  PRIMARY KEY(workspace_id, agent_id)
) STRICT;
