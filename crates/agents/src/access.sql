-- Preserve who initiated or joined saved work, including existing paired-device messages.
ALTER TABLE runs ADD COLUMN people TEXT NOT NULL DEFAULT '[]';
UPDATE runs SET people=(
  SELECT json_group_array(device) FROM (
    SELECT runs.actor->>'$.device_id' AS device WHERE runs.actor->>'$.kind'='person'
    UNION SELECT m.device_id FROM run_inputs i JOIN messages m ON m.id=i.ref
      WHERE i.run_id=runs.id AND m.device_id IS NOT NULL
  )
);

CREATE INDEX messages_authors ON messages(conversation_id, agent_id) WHERE agent_id IS NOT NULL;

-- Removing a seat or reassigning a task must not make its earlier content visible to a new audience.
ALTER TABLE conversations ADD COLUMN agent_access_history TEXT NOT NULL DEFAULT '[]';
CREATE TRIGGER conversation_agent_access_removed AFTER DELETE ON conversation_agents
WHEN EXISTS(SELECT 1 FROM conversations WHERE id=OLD.conversation_id)
BEGIN
  UPDATE conversations SET agent_access_history=json_insert(agent_access_history, '$[#]', OLD.agent_id)
    WHERE id=OLD.conversation_id AND NOT EXISTS(
      SELECT 1 FROM json_each(agent_access_history) WHERE value=OLD.agent_id
    );
END;
ALTER TABLE tasks ADD COLUMN agent_access_history TEXT NOT NULL DEFAULT '[]';
CREATE TRIGGER task_agent_access_changed AFTER UPDATE OF agent_id ON tasks
WHEN OLD.agent_id IS NOT NULL AND OLD.agent_id IS NOT NEW.agent_id
BEGIN
  UPDATE tasks SET agent_access_history=json_insert(agent_access_history, '$[#]', OLD.agent_id)
    WHERE id=OLD.id AND NOT EXISTS(
      SELECT 1 FROM json_each(agent_access_history) WHERE value=OLD.agent_id
    );
END;
