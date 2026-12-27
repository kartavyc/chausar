ALTER TABLE conversations ADD COLUMN channel_active_limit INTEGER NOT NULL DEFAULT 1 CHECK(channel_active_limit BETWEEN 1 AND 16);
ALTER TABLE conversations ADD COLUMN channel_handoff_limit INTEGER NOT NULL DEFAULT 8 CHECK(channel_handoff_limit BETWEEN 0 AND 32);
ALTER TABLE runs ADD COLUMN channel_request_id TEXT;
ALTER TABLE runs ADD COLUMN automatic_handoff INTEGER NOT NULL DEFAULT 0 CHECK(automatic_handoff IN (0,1));
CREATE INDEX runs_channel_handoffs ON runs(conversation_id,channel_request_id) WHERE automatic_handoff=1;

-- Assignments from the checklist have their own work chat. They still take a slot in the team.
CREATE VIEW agent_channel_runs AS
SELECT r.id, r.workspace_id, r.conversation_id, r.agent_id, r.state, r.rowid AS position,
       room.id AS room_id, room.state AS room_state, coalesce(room.channel_id,room.id) AS channel_id
FROM runs r
JOIN conversations work ON work.id=r.conversation_id AND work.workspace_id=r.workspace_id
LEFT JOIN tasks t ON t.workspace_id=r.workspace_id AND t.id=coalesce(r.task_id,
    CASE WHEN work.kind='work' AND work.about->>'$.type'='task' THEN work.about->>'$.id' END)
JOIN conversations room ON room.id=CASE WHEN t.about->>'$.type'='conversation' THEN t.about->>'$.id'
                                       ELSE r.conversation_id END AND room.workspace_id=r.workspace_id
WHERE room.kind='group' AND room.parent_id IS NULL AND room.origin<>'history_import';
