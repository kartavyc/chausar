-- A handover, stop, or app change invalidates earlier actions even when the
-- clock has not moved. The key stays on this computer with the app grant.
ALTER TABLE computer_control ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE computer_control ADD COLUMN app_key TEXT;
ALTER TABLE computer_control ADD COLUMN began_at INTEGER;
CREATE TRIGGER computer_control_change AFTER UPDATE OF state,app_key ON computer_control
WHEN NEW.state IS NOT OLD.state OR NEW.app_key IS NOT OLD.app_key
BEGIN
  UPDATE computer_control SET revision=revision+1,
    began_at=CASE WHEN NEW.state IN ('stopped','idle') THEN NULL
                  WHEN OLD.state='idle' THEN NEW.updated_at ELSE began_at END
    WHERE id=NEW.id;
END;
