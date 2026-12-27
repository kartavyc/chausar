-- Which of a server's tools the owner chose for this workspace (crates/connect/src/mcp/selection.rs).
-- NULL: no list was made, so every tool is offered as before. Named accounts of one server hold the
-- same list, so removing the original server cannot lift it from the accounts that stay.
ALTER TABLE mcp_servers ADD COLUMN selection TEXT;
