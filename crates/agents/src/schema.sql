CREATE TABLE agents(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, folder TEXT, lead INTEGER NOT NULL, pinned INTEGER NOT NULL,
  hidden INTEGER NOT NULL, position INTEGER NOT NULL, profile TEXT NOT NULL, state TEXT NOT NULL, origin TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX agents_ws ON agents(workspace_id, state);
CREATE UNIQUE INDEX agents_lead ON agents(workspace_id) WHERE lead=1;

CREATE TABLE conversations(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, title TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, pinned INTEGER NOT NULL,
  parent_id TEXT, branched_at INTEGER, about TEXT, summary TEXT, summary_upto INTEGER NOT NULL DEFAULT 0,
  read_upto INTEGER NOT NULL DEFAULT 0, learned_upto INTEGER NOT NULL DEFAULT 0, last_at INTEGER NOT NULL, origin TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX conversations_ws ON conversations(workspace_id, state, last_at);
CREATE TABLE conversation_agents(
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent_id TEXT NOT NULL, position INTEGER NOT NULL,
  PRIMARY KEY(conversation_id, agent_id)
) STRICT;
CREATE INDEX conversation_agents_agent ON conversation_agents(agent_id);

CREATE TABLE messages(
  seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, sender TEXT NOT NULL, agent_id TEXT, device_id TEXT, state TEXT NOT NULL,
  reply_to TEXT, run_id TEXT, turn INTEGER, provider TEXT, model TEXT, text TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0,
  edited_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX messages_conversation ON messages(conversation_id, seq);
CREATE INDEX messages_run ON messages(run_id) WHERE run_id IS NOT NULL;
CREATE TABLE message_parts(
  message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE, idx INTEGER NOT NULL, item TEXT, body TEXT NOT NULL,
  PRIMARY KEY(message_id, idx)
) STRICT;
CREATE TABLE message_edits(
  id INTEGER PRIMARY KEY, message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE, text TEXT NOT NULL, actor TEXT NOT NULL, at INTEGER NOT NULL
) STRICT;
CREATE INDEX message_edits_message ON message_edits(message_id);
CREATE TABLE message_reactions(
  message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE, actor TEXT NOT NULL, emoji TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(message_id, actor, emoji)
) STRICT;
-- Marks (Mn, Mc) count as letters so Hindi words stay whole.
CREATE VIRTUAL TABLE messages_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2 categories 'L* N* M* Co'");
INSERT INTO messages_fts(messages_fts, rank) VALUES('secure-delete', 1);

CREATE TABLE queued_messages(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, text TEXT NOT NULL, files TEXT NOT NULL, skills TEXT NOT NULL, reply_to TEXT, sender TEXT NOT NULL, reason TEXT NOT NULL,
  state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX queued_messages_next ON queued_messages(conversation_id, state, position);

CREATE TABLE runs(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent_id TEXT NOT NULL,
  parent_run_id TEXT, root_run_id TEXT NOT NULL, task_id TEXT, depth INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, key TEXT,
  state TEXT NOT NULL, goal TEXT, report TEXT, plan TEXT NOT NULL DEFAULT '[]', turn INTEGER NOT NULL DEFAULT 0, turn_open INTEGER NOT NULL DEFAULT 0,
  resumes INTEGER NOT NULL DEFAULT 0, checks INTEGER NOT NULL DEFAULT 0, failures INTEGER NOT NULL DEFAULT 0, budget TEXT NOT NULL, used TEXT NOT NULL DEFAULT '{}',
  choice TEXT NOT NULL, tried TEXT NOT NULL DEFAULT '[]', autonomy TEXT NOT NULL, output_schema TEXT, result TEXT, data TEXT, stuck TEXT, error TEXT, actor TEXT NOT NULL,
  created_at INTEGER NOT NULL, started_at INTEGER, ended_at INTEGER, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX runs_conversation ON runs(conversation_id, state);
CREATE INDEX runs_agent ON runs(agent_id, state);
CREATE INDEX runs_parent ON runs(parent_run_id) WHERE parent_run_id IS NOT NULL;
CREATE INDEX runs_recent ON runs(workspace_id, created_at);
CREATE UNIQUE INDEX runs_key ON runs(workspace_id, key) WHERE key IS NOT NULL;
-- What a run has been told, and in which turn. `turn` is null until it is delivered.
CREATE TABLE run_inputs(
  id INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE, kind TEXT NOT NULL, ref TEXT, text TEXT NOT NULL,
  turn INTEGER, at INTEGER NOT NULL
) STRICT;
CREATE INDEX run_inputs_run ON run_inputs(run_id, turn);
-- What holds a run open.
CREATE TABLE run_waits(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE, kind TEXT NOT NULL, key TEXT NOT NULL,
  title TEXT NOT NULL, until INTEGER, state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX run_waits_key ON run_waits(key, state);
CREATE UNIQUE INDEX run_waits_once ON run_waits(run_id, key) WHERE state='open';
-- Every tool call, so a restart knows what already happened.
CREATE TABLE run_calls(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE, turn INTEGER NOT NULL, name TEXT NOT NULL,
  title TEXT NOT NULL, effect TEXT NOT NULL, idempotent INTEGER NOT NULL, digest TEXT NOT NULL, input TEXT NOT NULL, output TEXT, approval_id TEXT,
  replay INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX run_calls_run ON run_calls(run_id, created_at);
CREATE INDEX run_calls_approval ON run_calls(approval_id) WHERE approval_id IS NOT NULL;
-- A runtime's own session for one agent in one conversation, and how much of the conversation it has seen.
CREATE TABLE agent_sessions(
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE, agent_id TEXT NOT NULL, provider_id TEXT NOT NULL, session TEXT,
  seen_upto INTEGER NOT NULL, usage TEXT NOT NULL, compact_next INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL,
  PRIMARY KEY(conversation_id, agent_id, provider_id)
) STRICT;

CREATE TABLE tasks(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, parent_id TEXT, parent_run_id TEXT, title TEXT NOT NULL, brief TEXT NOT NULL, outcome TEXT, criteria TEXT NOT NULL,
  agent_id TEXT, run_id TEXT, conversation_id TEXT, due_at INTEGER, priority INTEGER NOT NULL, position INTEGER NOT NULL, about TEXT, budget TEXT NOT NULL,
  overdue INTEGER NOT NULL DEFAULT 0, attempts INTEGER NOT NULL DEFAULT 0, evidence TEXT NOT NULL DEFAULT '[]', result TEXT, problem TEXT, state TEXT NOT NULL, origin TEXT NOT NULL,
  created_at INTEGER NOT NULL, ended_at INTEGER, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX tasks_ws ON tasks(workspace_id, state);
CREATE INDEX tasks_parent_run ON tasks(parent_run_id) WHERE parent_run_id IS NOT NULL;
CREATE TABLE task_links(task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE, needs_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE, PRIMARY KEY(task_id, needs_id)) STRICT;
CREATE INDEX task_links_needs ON task_links(needs_id);

CREATE TABLE memories(
  id TEXT PRIMARY KEY, seq INTEGER NOT NULL UNIQUE, workspace_id TEXT NOT NULL, agent_id TEXT, kind TEXT NOT NULL, text TEXT NOT NULL, subject TEXT, about TEXT,
  source TEXT NOT NULL, origin TEXT NOT NULL, confidence INTEGER NOT NULL, state TEXT NOT NULL, replaced_by TEXT, expires_at INTEGER,
  uses INTEGER NOT NULL DEFAULT 0, used_at INTEGER, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX memories_ws ON memories(workspace_id, state, kind);
CREATE INDEX memories_subject ON memories(workspace_id, subject) WHERE subject IS NOT NULL;
CREATE VIRTUAL TABLE memories_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2 categories 'L* N* M* Co'");
INSERT INTO memories_fts(memories_fts, rank) VALUES('secure-delete', 1);
CREATE TABLE memory_uses(memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE, run_id TEXT NOT NULL, conversation_id TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY(memory_id, run_id)) STRICT;

CREATE TABLE skills(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, state TEXT NOT NULL, origin TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX skills_name ON skills(workspace_id, name);
CREATE TABLE skill_versions(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, skill_id TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE, version INTEGER NOT NULL, description TEXT NOT NULL,
  body TEXT NOT NULL, meta TEXT NOT NULL, files TEXT NOT NULL, why TEXT NOT NULL, runs TEXT NOT NULL, actor TEXT NOT NULL, state TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(skill_id, version)
) STRICT;
CREATE TABLE skill_uses(
  skill_id TEXT NOT NULL REFERENCES skills(id) ON DELETE CASCADE, version INTEGER NOT NULL, run_id TEXT NOT NULL, outcome TEXT, at INTEGER NOT NULL,
  PRIMARY KEY(skill_id, run_id)
) STRICT;
