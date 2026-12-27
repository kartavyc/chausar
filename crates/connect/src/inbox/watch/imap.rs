//! Locate replies on the same IMAP account and exclude copies seen under other UIDs.
use super::{Connection, Inbound, OptionalExtension, Result, Tx, ingest, params, routing, thread};

pub(super) fn only_parent(it: &Inbound) -> bool {
    it.meta["references"]
        .as_array()
        .is_some_and(|refs| refs.is_empty() || (refs.len() == 1 && refs[0] == it.meta["in_reply_to"]))
}

// Some clients send only In-Reply-To, or put just that ID in References.
// It can locate the watched message even when the conversation has an older root.
pub(in crate::inbox) fn thread_for(tx: &Tx, c: &Connection, it: &Inbound) -> Result<Option<String>> {
    if c.connector != "mail" || !it.meta["imap_received_at"].is_i64() || !only_parent(it) {
        return Ok(None);
    }
    let Some(rfc) = it.meta["in_reply_to"].as_str() else { return Ok(None) };
    let Some((id, _)) = rfc.strip_prefix('<').and_then(|r| r.split_once('@')) else { return Ok(None) };
    let thread_id: Option<String> = tx
        .query_row(
            "SELECT t.id FROM inbox_messages m
             JOIN inbox_threads t ON t.id=m.thread_id AND t.waiting_on=m.id
             JOIN inbox_reply_watches w ON w.thread_id=t.id AND w.message_id=m.id
             WHERE m.id=? AND m.workspace_id=? AND t.workspace_id=m.workspace_id
             AND t.connection_id=? AND t.channel='mail' AND w.workspace_id=m.workspace_id
             AND w.state IN ('watching','due','changed') AND json_extract(m.meta,'$.message_id')=?",
            params![id, c.workspace_id, c.id, rfc],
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
