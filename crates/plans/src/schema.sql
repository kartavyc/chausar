-- What we know about the person Chausar works for: one sentence each, with where it comes from.
CREATE TABLE profile_facts(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, value TEXT,
  origin TEXT NOT NULL,
  -- When the person wrote, corrected or confirmed it here. Only their own later words outrank that.
  settled_at INTEGER,
  conversation_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX profile_facts_ws ON profile_facts(workspace_id, kind, created_at);
-- What the person took away, without what it said: the place it was read at and a hash of the
-- sentence, so that the same thing is not learnt again.
CREATE TABLE profile_removed(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, source_id TEXT, from_at INTEGER, to_at INTEGER,
  hash TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX profile_removed_ws ON profile_removed(workspace_id);

-- Ways to earn, and every version of each.
CREATE TABLE plan_options(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, version INTEGER NOT NULL,
  title TEXT NOT NULL, conversation_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX plan_options_ws ON plan_options(workspace_id, created_at);
CREATE TABLE plan_option_versions(
  option_id TEXT NOT NULL REFERENCES plan_options(id) ON DELETE CASCADE, version INTEGER NOT NULL,
  workspace_id TEXT NOT NULL, body TEXT NOT NULL, why TEXT NOT NULL, actor TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(option_id, version)
) STRICT;
-- What the person said against one, in their words, and what they said when they chose.
CREATE TABLE plan_option_words(
  id TEXT PRIMARY KEY, option_id TEXT NOT NULL REFERENCES plan_options(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, message_id TEXT, version INTEGER NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX plan_option_words_of ON plan_option_words(option_id, at);
