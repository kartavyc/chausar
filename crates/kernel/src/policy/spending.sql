-- Host history stays here when a workspace moves. Only the receipt knows
-- who paid, what happened, and whether the attempt can be retried.
CREATE TABLE account_payments(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    receipt_id TEXT NOT NULL UNIQUE,
    at INTEGER NOT NULL,
    currency TEXT NOT NULL,
    minor INTEGER NOT NULL CHECK(minor BETWEEN 0 AND 9007199254740991)
) STRICT;
CREATE INDEX account_payments_period ON account_payments(currency, at);
