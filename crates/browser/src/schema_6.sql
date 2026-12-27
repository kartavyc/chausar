-- A browser's network belongs to its local cookie jar. It cannot be swapped
-- under a signed-in tab or an agent with an outstanding permission.
ALTER TABLE browser_profiles ADD COLUMN network_proxy TEXT;
CREATE TRIGGER browser_profile_fixed_network BEFORE UPDATE OF network_proxy ON browser_profiles
WHEN NEW.network_proxy IS NOT OLD.network_proxy
BEGIN
  SELECT RAISE(ABORT, 'browser profile network is fixed');
END;
