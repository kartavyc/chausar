//! Teams keeps one inbox message per provider ID even when its text changes.

use super::{ID, ingest, rules};
use crate::{connection::Connection, connector::Inbound};
use chausar_kernel::{
    Ms, NewEvent, Result, Tx, new_id,
    rusqlite::{OptionalExtension, params},
};
use serde_json::json;

pub(in crate::inbox) fn file_edit(tx: &Tx, c: &Connection, source: &str, item: &Inbound) -> Result<bool> {
    let Some(enrollment) = item.meta["teams_enrollment"].as_str() else { return Ok(false) };
    let Some(evidence) = item.meta["teams_message"].as_str() else { return Ok(false) };
    let ws = &c.workspace_id;
    let saved: Option<(String, String, String, String, Option<Ms>)> = tx.query_row(
        "SELECT m.id, t.id, i.person_id, json_extract(m.meta,'$.teams_message'),
                json_extract(m.meta,'$.teams_edited_at')
         FROM inbox_seen s
         JOIN inbox_messages m ON m.id=s.message_id AND m.workspace_id=s.workspace_id AND m.external_id=s.external_id
         JOIN inbox_threads t ON t.id=m.thread_id AND t.workspace_id=m.workspace_id
         JOIN inbox_identities i ON i.id=m.identity_id AND i.workspace_id=m.workspace_id AND i.person_id=t.person_id
         WHERE s.workspace_id=? AND s.source=? AND s.external_id=? AND m.direction='in' AND m.sent_at=?
           AND t.channel=? AND t.connection_id=? AND t.external_thread=? AND t.group_chat=0
           AND i.channel=t.channel AND i.address=?
           AND json_extract(m.meta,'$.teams_enrollment')=? AND json_extract(m.meta,'$.teams_message') IS NOT NULL",
        params![ws, source, item.external_id, item.sent_at, ID, c.id, item.thread, item.from, enrollment],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    ).optional()?;
    let Some((id, thread, person, prior_evidence, prior_edit)) = saved else { return Ok(false) };
    let edited_at = item.meta["teams_edited_at"].as_i64();
    if evidence == prior_evidence || edited_at < prior_edit {
        return Ok(false);
    }

    // The arrival stays put. A repeat of earlier text still needs a new review.
    tx.execute(
        "UPDATE inbox_messages SET text=?, meta=json_set(meta,'$.teams_message',?,
         '$.teams_edited_at',?,'$.teams_edit_revision',?) WHERE id=?",
        params![item.text, evidence, edited_at, new_id("teams_edit"), id],
    )?;
    chausar_net::seen::remember_text(tx, ws, &item.text, tx.now)?;
    if rules::is_opt_out(&item.text) {
        ingest::record_opt_out(tx, c, item, &person, &id)?;
    }
    tx.emit(NewEvent::new(
        ws,
        "inbox",
        "edited",
        &thread,
        json!({"thread_id": thread, "message_id": id, "channel": ID, "untrusted": true}),
    ))?;
    Ok(true)
}
