ALTER TABLE model_client_keys ADD COLUMN audience TEXT NOT NULL DEFAULT 'model'
  CHECK (audience IN ('model', 'mcp'));
