-- Keep bindings even when the runtime starts a new session in the same chat.
-- The suffix after the last # is resume metadata. JSON splitting preserves any # in an opaque ID.
CREATE TABLE agent_session_history(
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL,
  provider_id TEXT NOT NULL,
  session TEXT NOT NULL,
  session_key TEXT GENERATED ALWAYS AS (CASE WHEN instr(session, '#') = 0 THEN session ELSE
    substr(session, 1, length(session) - 1 - length(json_extract(
      '[' || replace(json_quote(session), '#', '","') || ']', '$[#-1]'
    ))) END) STORED
) STRICT;
CREATE UNIQUE INDEX agent_session_history_chat ON agent_session_history(conversation_id, agent_id, provider_id, session_key);
CREATE INDEX agent_session_history_provider ON agent_session_history(provider_id, session_key);

INSERT OR IGNORE INTO agent_session_history(conversation_id,agent_id,provider_id,session)
SELECT conversation_id,agent_id,provider_id,session FROM agent_sessions WHERE session IS NOT NULL;

CREATE TRIGGER agent_session_history_start AFTER INSERT ON agent_sessions WHEN NEW.session IS NOT NULL
BEGIN
  INSERT INTO agent_session_history(conversation_id,agent_id,provider_id,session)
  VALUES(NEW.conversation_id,NEW.agent_id,NEW.provider_id,NEW.session) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER agent_session_history_resume AFTER UPDATE OF session ON agent_sessions WHEN NEW.session IS NOT NULL
BEGIN
  INSERT INTO agent_session_history(conversation_id,agent_id,provider_id,session)
  VALUES(NEW.conversation_id,NEW.agent_id,NEW.provider_id,NEW.session) ON CONFLICT DO NOTHING;
END;
