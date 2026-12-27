-- Sign-in to a remote MCP server: where its tokens come from and when the access token runs out.
-- The tokens themselves are in the vault under `mcp:<id>:`; this holds nothing secret.
ALTER TABLE mcp_servers ADD COLUMN oauth TEXT;
