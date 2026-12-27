-- Where an MCP server's saved secrets may go (crates/connect/src/mcp_place.rs).
-- agreed: the program or address the owner agreed to; marks: a keyed hash of each secret's value,
-- so a copy is known again; asking: the question waiting for the owner. NULL marks: stored before
-- this rule, agreed for where it is at the next start.
ALTER TABLE mcp_servers ADD COLUMN agreed TEXT;
ALTER TABLE mcp_servers ADD COLUMN marks TEXT;
ALTER TABLE mcp_servers ADD COLUMN asking TEXT;
