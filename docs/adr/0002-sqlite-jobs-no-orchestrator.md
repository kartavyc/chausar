# 2. Durable execution inside SQLite

**Decision.** Jobs, saved steps, waits, receipts and the event log live in the engine's SQLite database. No Temporal, Restate or external queue.

**Why.** Chausar must run on a laptop with nothing else installed and behave the same on a VPS. The concepts that matter (journaled steps, leases, signals, idempotency) are small. Deterministic replay of arbitrary code is not needed because nodes and steps are journaled explicitly.

**Cost.** One engine process owns a database. Scaling out means more engines with agents assigned to them, not many workers on one database. PostgreSQL can be added behind `Db` if a hosted multi-tenant service needs it; nothing here claims it exists.
