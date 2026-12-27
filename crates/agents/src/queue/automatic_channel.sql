-- Automatic provider access is consent for this engine only.
CREATE TABLE channel_automatic_routing(
  conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE channel_route_requests(
  id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL, request_key TEXT, fingerprint TEXT NOT NULL,
  state TEXT NOT NULL CHECK(state IN ('pending','settled')), updated_at INTEGER NOT NULL,
  UNIQUE(conversation_id,request_key)
) STRICT;
