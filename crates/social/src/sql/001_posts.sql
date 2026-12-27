-- One row per post. A post is for one account of one client, or for nobody yet (then it is on the
-- list to post by hand). `bound` is the fingerprint of everything the owner said yes to; `agreed`
-- keeps those fields so that a change can be named.
CREATE TABLE social_posts(
  id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL,
  channel TEXT NOT NULL, connection_id TEXT, about_id TEXT, piece_id TEXT,
  file_id TEXT, file_name TEXT, file_path TEXT, file_mime TEXT, file_size INTEGER, file_sha256 TEXT,
  text TEXT NOT NULL, alt_text TEXT, public_url TEXT,
  lines TEXT NOT NULL DEFAULT '[]', ad INTEGER NOT NULL DEFAULT 0, ai_made INTEGER NOT NULL DEFAULT 0,
  due_at INTEGER NOT NULL,
  state TEXT NOT NULL,
  bound TEXT, agreed TEXT, approval_id TEXT, approved_by TEXT, approved_at INTEGER,
  note TEXT, note_code TEXT, note_data TEXT,
  receipt_id TEXT, platform_id TEXT, link TEXT, done_by TEXT, done_how TEXT, done_at INTEGER, said_posted_at INTEGER,
  author TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX social_posts_due ON social_posts(workspace_id, due_at);
CREATE INDEX social_posts_state ON social_posts(workspace_id, state);

-- What a platform reported about a post, and when we read it. Only ever written from what the
-- platform answered; nothing a person types goes here.
CREATE TABLE social_numbers(
  post_id TEXT NOT NULL REFERENCES social_posts(id), name TEXT NOT NULL, value INTEGER NOT NULL, read_at INTEGER NOT NULL, source TEXT NOT NULL,
  PRIMARY KEY(post_id, name, read_at)
) STRICT;
