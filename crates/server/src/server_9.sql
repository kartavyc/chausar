-- Engine-local permission. A generic settings write must never be able to enable this.
CREATE TABLE chrome_access(
  id INTEGER PRIMARY KEY CHECK(id=1),
  enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
  revision TEXT NOT NULL,
  changed_at INTEGER NOT NULL
) STRICT;
INSERT INTO chrome_access VALUES(1,0,'initial',0);
ALTER TABLE pairings ADD COLUMN chrome_grant TEXT;

-- Older panels sent this platform and the desktop issued these named member codes.
-- Neither was issued under a host grant. Leave other devices and invitations alone.
UPDATE devices SET revoked_at=CAST(unixepoch('subsec')*1000 AS INTEGER)
WHERE platform='Chrome panel' AND revoked_at IS NULL;
UPDATE pairings SET expires_at=0
WHERE used_at IS NULL AND role='member' AND name GLOB 'Chrome · *';
