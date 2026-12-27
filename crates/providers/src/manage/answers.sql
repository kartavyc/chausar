-- Being signed in is not proof. Only an answer is.
ALTER TABLE providers DROP COLUMN proven_at;
-- When a model last answered with this key, address and account. NULL: never.
ALTER TABLE providers ADD COLUMN answered_at INTEGER;
-- A short mark of the account seen last, to notice when it becomes another one.
ALTER TABLE providers ADD COLUMN known_as TEXT;
