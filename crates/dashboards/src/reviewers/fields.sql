-- A local pairing outside the source workspace. No copy of the record or
-- choice text. The binding pins the indices to the exact reviewed schema.
CREATE TABLE dashboard_page_fields (
    dashboard_id TEXT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
    page_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    destination TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    widget TEXT NOT NULL,
    record_id TEXT NOT NULL,
    choices TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    binding TEXT NOT NULL,
    revision TEXT NOT NULL UNIQUE,
    PRIMARY KEY(dashboard_id,page_id,device_id)
) STRICT;
CREATE INDEX dashboard_fields_recipient ON dashboard_page_fields(device_id,destination,expires_at);
CREATE TRIGGER dashboard_fields_clear AFTER UPDATE OF version, archived_at, held_by ON dashboards
BEGIN
  DELETE FROM dashboard_page_fields WHERE dashboard_id=NEW.id;
END;
