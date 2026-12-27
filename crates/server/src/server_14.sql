ALTER TABLE device_teams ADD COLUMN allow_personal_integrations INTEGER NOT NULL DEFAULT 1
    CHECK (allow_personal_integrations IN (0,1));

-- Connect reads this projection even from a queued operation with no device context.
CREATE VIEW restricted_tool_workspaces AS
    SELECT shared_id AS workspace_id FROM device_teams WHERE allow_personal_integrations=0
    UNION ALL
    SELECT first_id FROM device_teams WHERE allow_personal_integrations=0
    UNION ALL
    SELECT second_id FROM device_teams WHERE allow_personal_integrations=0;
