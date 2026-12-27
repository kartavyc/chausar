-- Which interrupted chats must never go through automatic turn replay, even
-- if the session is subsequently forgotten or the default provider changes.
ALTER TABLE runs ADD COLUMN codex_provider TEXT;
-- Pre-upgrade chats have no receipt. Hold possible Codex interruptions
-- out of automatic replay without attributing them to any login.
UPDATE runs SET codex_provider=''
 WHERE turn_open=1 AND state='working' AND kind='chat' AND (
    json_extract(choice,'$.provider_id')='codex'
    OR (json_extract(choice,'$.provider_id') IS NULL AND EXISTS(
        SELECT 1 FROM agent_sessions s WHERE s.conversation_id=runs.conversation_id
          AND s.agent_id=runs.agent_id AND s.provider_id='codex')));
-- Account and turn evidence stays on this engine and dies with the session.
ALTER TABLE agent_sessions ADD COLUMN codex_turn TEXT;
