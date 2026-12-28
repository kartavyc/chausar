-- The exact priced terms of a playbook invoice. A pending correction can replace them only in
-- the transaction that replaces the draft. An adjustment records the original bill amount it uses.
ALTER TABLE market_bills ADD COLUMN invoice_terms TEXT;
ALTER TABLE market_bills ADD COLUMN pending_terms TEXT;
ALTER TABLE market_bills ADD COLUMN adjust_from INTEGER;
CREATE INDEX market_bills_invoice ON market_bills(workspace_id, invoice);
