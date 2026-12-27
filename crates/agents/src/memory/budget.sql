-- A note's audience is not necessarily the agent whose allowance it uses.
-- Corrections can change origin, so keep attribution separate from provenance.
ALTER TABLE agents ADD COLUMN memory_limit INTEGER CHECK(memory_limit BETWEEN 0 AND 1000000);
ALTER TABLE memories ADD COLUMN saved_by_agent TEXT;
-- A private note always counts for its own agent. For older shared notes require
-- an unchanged record, a matching agent and the recorded run in the same workspace.
-- Leave uncertain notes unassigned. Never infer authorship from names or text.
UPDATE memories SET saved_by_agent = (
    SELECT a.id FROM agents a JOIN runs r ON r.agent_id=a.id AND r.workspace_id=a.workspace_id
    WHERE a.workspace_id=memories.workspace_id AND r.id=json_extract(memories.origin,'$.run_id')
      AND json_extract(memories.origin,'$.by')='agent:'||a.id
) WHERE agent_id IS NULL AND updated_at=created_at AND json_valid(origin);
CREATE INDEX memories_budget ON memories(workspace_id,coalesce(agent_id,saved_by_agent),seq DESC);
