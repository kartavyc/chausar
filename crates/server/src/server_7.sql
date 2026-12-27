-- Private human messages are local to the issuing engine and a continuous
-- workspace grant. A sequence is local to a pair, never a global activity counter.
CREATE TABLE direct_messages(
 workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
 first_key TEXT NOT NULL, second_key TEXT NOT NULL,
 seq INTEGER NOT NULL, sender TEXT NOT NULL, client_id TEXT NOT NULL,
 body TEXT NOT NULL, reply_to INTEGER, sent_at INTEGER NOT NULL,
 seen INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(workspace_id,first_key,second_key,seq),
 UNIQUE(workspace_id,sender,client_id),
 CHECK(first_key < second_key AND sender IN (first_key,second_key))
) STRICT;
CREATE INDEX direct_unread ON direct_messages(workspace_id,first_key,second_key,sender,seq) WHERE seen=0;
