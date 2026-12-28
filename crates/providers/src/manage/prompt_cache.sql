CREATE TABLE provider_prompt_cache (
  provider_id TEXT NOT NULL REFERENCES providers(id) ON DELETE CASCADE,
  workspace_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
  mode TEXT NOT NULL CHECK (mode IN ('default', 'one_hour', 'no_request')),
  version TEXT NOT NULL,
  CHECK (workspace_id IS NOT NULL OR mode <> 'no_request'),
  UNIQUE (provider_id, workspace_id)
) STRICT;

CREATE UNIQUE INDEX provider_prompt_cache_host ON provider_prompt_cache(provider_id)
  WHERE workspace_id IS NULL;
