-- An MCP server can be switched off without being removed, and can use an app the owner
-- registered by hand (the id is not secret; its secret is in the vault under `mcp:<id>:client_secret`).
ALTER TABLE mcp_servers ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1;
ALTER TABLE mcp_servers ADD COLUMN client_id TEXT;
