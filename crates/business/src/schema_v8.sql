-- The billing identity used on new issued invoices and receipts for standalone payments.
-- Its workspace is the document's workspace. No contact details or customer record are copied.
CREATE TABLE money_buyers(
  document_id TEXT PRIMARY KEY REFERENCES objects(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  street TEXT,
  locality TEXT
) STRICT;
