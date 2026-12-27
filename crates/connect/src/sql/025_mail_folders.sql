ALTER TABLE outlook_folder_sync RENAME TO mail_folder_sync;

CREATE INDEX inbox_messages_mail_copy ON inbox_messages(
  workspace_id, coalesce(json_extract(meta,'$.message_id'),json_extract(meta,'$.imap_message_hash'))
) WHERE direction='in' AND json_extract(meta,'$.approval_mailbox') IS NOT NULL;
