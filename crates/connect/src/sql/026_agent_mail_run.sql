-- Open the cancellation cards for one agent turn without scanning the inbox.
CREATE INDEX inbox_agent_mail_run ON inbox_messages(workspace_id, json_extract(meta,'$.agent_mail_run'))
WHERE direction='out' AND json_extract(meta,'$.agent_mail_run') IS NOT NULL;
