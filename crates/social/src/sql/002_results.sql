-- Only the host owner's entries. Platform readings remain in social_numbers.
-- An empty slot retains its generation so an old save cannot undo a removal.
CREATE TABLE social_results(
  post_id TEXT NOT NULL REFERENCES social_posts(id) ON DELETE CASCADE,
  days INTEGER NOT NULL CHECK(days IN (1, 7)),
  binding TEXT NOT NULL,
  generation TEXT NOT NULL,
  previous TEXT,
  reading TEXT CHECK(reading IS NULL OR json_valid(reading)),
  saved_at INTEGER,
  CHECK((reading IS NULL) = (saved_at IS NULL)),
  PRIMARY KEY(post_id, days)
) STRICT;
CREATE INDEX social_results_tag ON social_results(json_extract(reading, '$.tag')) WHERE reading IS NOT NULL;
