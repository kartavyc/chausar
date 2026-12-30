-- A grant belongs to one protected snapshot. Existing links stay fixed.
-- Rollback keeps only a version and a digest, never another copy of someone's data.
ALTER TABLE dashboard_shares ADD COLUMN published_version INTEGER;
ALTER TABLE dashboard_shares ADD COLUMN published_at INTEGER;
ALTER TABLE dashboard_shares ADD COLUMN snapshot_mark TEXT;
ALTER TABLE dashboard_shares ADD COLUMN previous_version INTEGER;
ALTER TABLE dashboard_shares ADD COLUMN previous_mark TEXT;
ALTER TABLE dashboard_shares ADD COLUMN follow_scope TEXT;
ALTER TABLE dashboard_shares ADD COLUMN follow_guard TEXT;
ALTER TABLE dashboard_shares ADD COLUMN follow_receipt TEXT;

-- Closing or moving a link must destroy its authority, even if it is later reopened.
CREATE TRIGGER dashboard_close_follow AFTER UPDATE OF revoked_at ON dashboard_shares
WHEN NEW.revoked_at IS NOT NULL AND NEW.follow_scope IS NOT NULL
BEGIN
  UPDATE dashboard_shares SET follow_scope=NULL, follow_guard=NULL, follow_receipt=NULL
  WHERE token_hash=NEW.token_hash;
END;

-- Handing control back and taking it again must not revive a past review.
CREATE TRIGGER dashboard_change_authority AFTER UPDATE OF held_by ON dashboards
WHEN NEW.held_by IS NOT OLD.held_by
BEGIN
  UPDATE dashboard_shares SET follow_guard=NULL
  WHERE dashboard_id=NEW.id AND follow_scope IS NOT NULL;
END;
