-- Everyone but the owner who wrote, changed or started it, as JSON. Empty when all of it is the
-- owner's. Missing when that is not known, which holds it to the most careful level.
ALTER TABLE workflow_versions ADD COLUMN hands TEXT;
ALTER TABLE workflow_runs ADD COLUMN hands TEXT;
ALTER TABLE routines ADD COLUMN hands TEXT;
UPDATE workflow_versions SET hands='[]' WHERE by='owner';
UPDATE routines SET hands='[]' WHERE origin='owner'
  AND NOT EXISTS(SELECT 1 FROM events e WHERE e.entity_id=routines.id AND e.topic='routines' AND e.kind='updated' AND e.actor<>'owner');
UPDATE workflow_runs SET hands='[]' WHERE parent_step_id IS NULL
  AND (cause->>'$.by'='owner' OR cause->>'$.by' LIKE 'system:%' AND cause->>'$.source' IN ('schedule','webhook'))
  AND CASE
    WHEN routine_id IS NOT NULL THEN EXISTS(SELECT 1 FROM routines r WHERE r.id=routine_id AND r.hands='[]')
    WHEN version IS NOT NULL THEN EXISTS(SELECT 1 FROM workflow_versions v WHERE v.workflow_id=workflow_runs.workflow_id AND v.version=workflow_runs.version AND v.hands='[]')
    ELSE cause->>'$.by'='owner' END;
