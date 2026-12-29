//! Locate replies on the same IMAP account and exclude copies seen under other UIDs.
use super::{Connection, Inbound, OptionalExtension, Result, Tx, ingest, params, routing, thread};

pub(super) fn only_parent(it: &Inbound) -> bool {
    it.meta["references"]
        .as_array()
        .is_some_and(|refs| refs.is_empty() || (refs.len() == 1 && refs[0] == it.meta["in_reply_to"]))
}

// Some clients send only In-Reply-To, or put just that ID in References.
// Match our own confirmed outgoing Message-ID, even when there is no reminder.
// Reminder matching and sender authentication have their own, separate checks.
pub(in crate::inbox) fn thread_for(tx: &Tx, c: &Connection, it: &Inbound) -> Result<Option<String>> {
    if c.connector != "mail" || !it.meta["imap_received_at"].is_i64() || !only_parent(it) {
        return Ok(None);
    }
    let Some(rfc) = it.meta["in_reply_to"].as_str() else { return Ok(None) };
    let Some((id, _)) = rfc.strip_prefix('<').and_then(|r| r.split_once('@')) else { return Ok(None) };
    let Some(mailbox) = crate::inbox::direct_email::mailbox_hash(c) else { return Ok(None) };
    let thread_id: Option<String> = tx
        .query_row(
            "SELECT t.id FROM inbox_messages m
             JOIN inbox_threads t ON t.id=m.thread_id
             JOIN inbox_outbox o ON o.id=m.id AND o.workspace_id=m.workspace_id
             WHERE m.id=?1 AND m.workspace_id=?2 AND t.workspace_id=m.workspace_id
             AND t.connection_id=?3 AND t.channel='mail' AND t.group_chat=0
             AND m.direction='out' AND o.state IN ('sent','delivered','read')
             AND m.external_id=?4 AND json_extract(m.meta,'$.message_id')=?4
             AND json_extract(m.meta,'$.approval_mailbox')=?5",
            params![id, c.workspace_id, c.id, rfc, mailbox],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = thread_id else { return Ok(None) };
    let t = thread(tx, &c.workspace_id, &id)?;
    let expected = routing::recipient(tx, &t).ok();
    Ok(expected.is_some_and(|to| to.eq_ignore_ascii_case(&it.from)).then_some(id))
}

pub(in crate::inbox) fn duplicate(c: &Connection, it: &Inbound, batch: &[Inbound]) -> bool {
    c.connector == "mail"
        && it.meta["imap_received_at"].is_i64()
        && batch.iter().any(|other| {
            other.external_id != it.external_id && other.meta["message_id"] == it.meta["message_id"]
        })
}

pub(super) fn replayed(tx: &Tx, c: &Connection, incoming: &str, rfc: Option<&str>) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_seen s JOIN inbox_messages m ON m.id=s.message_id
         WHERE s.source=? AND s.workspace_id=? AND m.id<>? AND json_extract(m.meta,'$.message_id')=?)",
        params![ingest::source(c), c.workspace_id, incoming, rfc],
        |r| r.get(0),
    )?)
}
