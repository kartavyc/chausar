ALTER TABLE mcp_servers ADD COLUMN event_epoch INTEGER NOT NULL DEFAULT 0;

CREATE TRIGGER mcp_event_revoke
AFTER UPDATE OF enabled, transport, asking, offer_grant, oauth, name, client_id, state ON mcp_servers
WHEN OLD.enabled IS NOT NEW.enabled OR OLD.transport IS NOT NEW.transport
  OR OLD.asking IS NOT NEW.asking OR OLD.offer_grant IS NOT NEW.offer_grant
  OR (OLD.oauth IS NULL) <> (NEW.oauth IS NULL)
  OR OLD.name IS NOT NEW.name OR OLD.client_id IS NOT NEW.client_id
  OR (NEW.state = 'removed' AND OLD.state <> 'removed')
BEGIN
  UPDATE mcp_servers SET event_epoch = event_epoch + 1 WHERE id = NEW.id;
END;
