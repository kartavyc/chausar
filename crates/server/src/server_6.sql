-- Local identities belong to a continuous grant, never a device name. Give
-- confirmed devices already in the same team one starting identity there.
ALTER TABLE devices ADD COLUMN task_keys TEXT NOT NULL DEFAULT '{}';
UPDATE devices AS d
   SET task_keys=json_object('rooms',json_object(t.shared_id, lower(hex(randomblob(16)))))
  FROM device_teams AS t
 WHERE d.team_room IN (t.first_id,t.second_id) AND d.role='member' AND d.revoked_at IS NULL
   AND json_valid(d.workspaces) AND EXISTS(SELECT 1 FROM json_each(CASE WHEN json_valid(d.workspaces) THEN d.workspaces ELSE '[]' END) WHERE value=t.shared_id)
   AND EXISTS(SELECT 1 FROM json_each(CASE WHEN json_valid(d.workspaces) THEN d.workspaces ELSE '[]' END) WHERE value=d.team_room);
UPDATE devices AS d SET task_keys=(
  SELECT a.task_keys FROM devices a WHERE a.team_room=d.team_room AND a.task_keys<>'{}'
  ORDER BY a.id LIMIT 1
) WHERE d.task_keys<>'{}';
