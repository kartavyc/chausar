-- A run input or goal can contain a person's directions without a chat message.
-- Keep this proof on the engine that authenticated the person.
CREATE TABLE channel_instruction_origins(
  run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
  input_id INTEGER UNIQUE REFERENCES run_inputs(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK(role IN ('owner','member','unknown')),
  device_id TEXT,
  CHECK(role<>'member' OR device_id IS NOT NULL)
) STRICT;
CREATE INDEX channel_instruction_origins_run ON channel_instruction_origins(run_id);

-- Older goals can still shape a recovered run after the goal is replaced.
INSERT INTO channel_instruction_origins(run_id,role)
SELECT r.id,'unknown' FROM runs r JOIN conversations c ON c.id=r.conversation_id
WHERE c.kind='group' AND r.kind='chat' AND r.goal IS NOT NULL
  AND coalesce(r.goal_by->>'$.by.kind','owner') IN ('owner','person');
