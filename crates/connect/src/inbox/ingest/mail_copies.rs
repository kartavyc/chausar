//! IMAP UIDs belong to a folder and validity. Graph copies and older Outlook IDs
//! can also change. Match proven deliveries within the same mailbox before emitting.

use super::*;

pub(super) fn previous(tx: &Tx, c: &Connection, it: &Inbound, mailbox: &str) -> Result<Option<String>> {
    if c.connector != "mail" && (c.connector != "outlook" || it.meta["outlook_immutable"] != true) {
        return Ok(None);
    }
    let raw_hash = it.meta["imap_message_hash"].as_str();
    let Some(key) = it.meta["message_id"].as_str().or(raw_hash) else { return Ok(None) };
    // A Message-ID can be reused. Require the filed mail to agree, and compare
    // the full MIME digest when both sides have it. Older Inbox mail lacks a digest.
    Ok(tx
        .query_row(
            "SELECT m.id FROM inbox_messages m JOIN inbox_threads t ON t.id=m.thread_id
             JOIN inbox_identities i ON i.id=m.identity_id
             WHERE m.workspace_id=? AND m.direction='in'
               AND json_extract(m.meta,'$.approval_mailbox') IS NOT NULL
               AND json_extract(m.meta,'$.approval_mailbox')=?
               AND coalesce(json_extract(m.meta,'$.message_id'),json_extract(m.meta,'$.imap_message_hash'))=?
               AND t.workspace_id=m.workspace_id AND t.channel=? AND i.address=?
               AND m.sent_at=? AND m.subject IS ? AND m.text=? AND m.attachments=?
               AND json_extract(m.meta,'$.in_reply_to') IS ? AND json_extract(m.meta,'$.references')=?
               AND (? IS NULL OR json_extract(m.meta,'$.imap_message_hash') IS NULL
                    OR json_extract(m.meta,'$.imap_message_hash')=?)
             ORDER BY m.received_at, m.id LIMIT 1",
            params![
                c.workspace_id,
                mailbox,
                key,
                c.connector,
                it.from,
                it.sent_at,
                it.subject,
                it.text,
                serde_json::to_string(&it.attachments)?,
                it.meta["in_reply_to"].as_str(),
                it.meta["references"].to_string(),
                raw_hash,
                raw_hash,
            ],
            |r| r.get(0),
        )
        .optional()?)
}
