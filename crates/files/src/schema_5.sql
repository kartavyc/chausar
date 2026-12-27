-- One upload receipt per device operation. A missing receipt never authorizes an overwrite.
ALTER TABLE files ADD COLUMN upload_key TEXT;
CREATE UNIQUE INDEX files_upload_key ON files(workspace_id,upload_key) WHERE upload_key IS NOT NULL;
