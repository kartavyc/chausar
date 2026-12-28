-- A tab predating chat ownership has no conversation. Never infer one from a URL or title.
ALTER TABLE browser_tabs ADD COLUMN conversation_id TEXT;
ALTER TABLE browser_tabs ADD COLUMN chat_isolated INTEGER NOT NULL DEFAULT 0 CHECK (chat_isolated IN (0,1));

-- An explicit owner selection is for one agent in one conversation, on this computer.
CREATE TABLE browser_tab_shares(
  workspace_id TEXT NOT NULL, tab_id TEXT NOT NULL, conversation_id TEXT NOT NULL,
  agent_id TEXT NOT NULL, chat_isolated INTEGER NOT NULL CHECK (chat_isolated IN (0,1)),
  PRIMARY KEY(workspace_id, tab_id, conversation_id, agent_id)
) STRICT;
