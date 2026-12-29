-- The login at deletion cannot establish who held an existing session.
-- Leave pre-upgrade bindings unverified, including when they are resumed.
ALTER TABLE agent_session_history ADD COLUMN destination TEXT;
