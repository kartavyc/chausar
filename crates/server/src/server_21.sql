-- Local clients share one rolling allowance for each agent, even across key rotation.
CREATE TABLE client_request_limit (
  singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
  per_hour INTEGER NOT NULL CHECK (per_hour IN (30, 60, 120, 300, 1000))
) STRICT;
INSERT INTO client_request_limit VALUES (1, 30);

CREATE TABLE client_requests (
  agent_id TEXT NOT NULL,
  accepted_at INTEGER NOT NULL
) STRICT;
CREATE INDEX client_requests_expiry ON client_requests(accepted_at);
CREATE INDEX client_requests_agent ON client_requests(agent_id);
