-- A tool server's setup that the owner offers to workspaces (crates/connect/src/mcp/offers.rs).
-- It holds no secret: environment variables and headers by name only. It stays when the server it was
-- made from is removed and when no workspace has it any more.
-- tools: the fixed list it may ever give. future: also offer it when a workspace is created.
CREATE TABLE mcp_offers(
  id TEXT PRIMARY KEY, title TEXT NOT NULL, transport TEXT NOT NULL, tools TEXT NOT NULL,
  future INTEGER NOT NULL CHECK(future IN (0, 1)), version TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
-- One row while a workspace is offered it. Offering again after taking it back makes a new id.
CREATE TABLE mcp_offer_workspaces(
  id TEXT PRIMARY KEY, offer_id TEXT NOT NULL, workspace_id TEXT NOT NULL, created_at INTEGER NOT NULL,
  UNIQUE(offer_id, workspace_id)
) STRICT;
-- On a server set up from an offer: which offer, and the row above it was switched on under.
ALTER TABLE mcp_servers ADD COLUMN offer_id TEXT;
ALTER TABLE mcp_servers ADD COLUMN offer_grant TEXT;
