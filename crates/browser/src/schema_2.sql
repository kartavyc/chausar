-- Which agents the owner lets use a named browser profile (and so its sign-ins). The shared profile
-- is open to every agent and an agent's own profile is its alone, so neither has a row here.
CREATE TABLE browser_profile_agents(
  profile_id TEXT NOT NULL, workspace_id TEXT NOT NULL, agent_id TEXT NOT NULL, created_at INTEGER NOT NULL,
  PRIMARY KEY(profile_id, agent_id)
) STRICT;
