//! The cap belongs to the line and the other number, even after reconnecting.
//! There is no time-based release. A held draft remains available for review.
use super::*;
use crate::adapters::sendblue as api;
use crate::connection;
use crate::inbox::{self, ingest};
use chausar_kernel::{Dispatch, Tx};

const CAP: u32 = 140;

pub(super) fn changed() -> Error {
    Error::conflict("Open the original direct conversation in Inbox and check the Sendblue number.")
}

pub(super) fn gate(
    ctx: &Ctx,
    tx: &Tx,
    t: &Thread,
    m: &Message,
    to: &str,
    stamp: Option<&mut Value>,
) -> Result<()> {
    if !ctx.is_host_owner() {
        return Err(api::owner_required());
    }
    if t.group_chat || t.external_thread != to || t.state == inbox::ThreadState::Closed {
        return Err(changed());
    }
    let ws = &t.workspace_id;
    let person = inbox::person(tx, ws, t.person_id.as_deref().ok_or_else(changed)?)?;
    if person.opted_out_at.is_some() || person.asked_forgotten {
        return Err(Error::new(Code::Denied, "They asked not to be contacted. Nothing was sent."));
    }
    let row = connection::get(tx, ws, t.connection_id.as_deref().ok_or_else(changed)?)?;
    let line = api::line(&row)?;
    // Only the authenticated receive route files Sendblue messages. Require
    // one on this exact connection, including after a disconnect and repair.
    let (since, reply): (Ms, String) = tx.query_row(
        "SELECT m.sent_at, m.id FROM inbox_messages m
         JOIN inbox_seen s ON s.workspace_id=m.workspace_id AND s.message_id=m.id AND s.external_id=m.external_id
         JOIN inbox_identities i ON i.id=m.identity_id AND i.workspace_id=m.workspace_id
         WHERE m.workspace_id=? AND m.thread_id=? AND m.direction='in' AND s.source=?
           AND i.person_id=? AND i.channel='sendblue' AND i.address=?
         ORDER BY m.sent_at DESC, m.rowid DESC LIMIT 1",
        params![ws,t.id,ingest::source(&row),person.id,to], |r| Ok((r.get(0)?, r.get(1)?))
    ).optional()?.ok_or_else(changed)?;
    // A send and a reply can share a millisecond. The reply known at
    // claim time disambiguates them, even for a draft written much earlier.
    if let Some(meta) = stamp {
        meta["sendblue_line"] = json!(line);
        meta["sendblue_reply"] = json!(reply);
        meta["sendblue_attempt"] = json!(tx.now);
    }
    // Claim and count in the same writer transaction. A rejected attempt
    // releases its place, a pending send has already taken one, and delivery
    // updates never move the time at which a message was accepted.
    let (count, unclear): (u32, bool) = tx.query_row(
        "SELECT count(*),coalesce(max(o.state='uncertain'),0)
         FROM inbox_threads t
         JOIN inbox_messages m ON m.thread_id=t.id AND m.workspace_id=t.workspace_id
         JOIN inbox_outbox o ON o.workspace_id=m.workspace_id AND o.id=m.id AND o.thread_id=t.id
         WHERE t.workspace_id=? AND t.channel='sendblue' AND t.external_thread=? AND t.group_chat=0
           AND m.direction='out' AND json_extract(m.meta,'$.sendblue_line')=? AND m.id<>?
           AND (o.state IN ('sending','uncertain') OR (o.state IN ('sent','delivered','read') AND
                (m.sent_at>?5 OR (m.sent_at=?5 AND json_extract(m.meta,'$.sendblue_reply')=?6))))",
        params![ws, to, line, m.id, since, reply],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if unclear {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Check the earlier Sendblue message and settle its receipt in Activity first.",
        ));
    }
    if count >= CAP {
        return Err(Error::new(
            Code::NotAllowedNow,
            "140 Sendblue messages have gone unanswered. Wait for this person to reply.",
        )
        .recovery("After they reply, review the saved text in Inbox and send it again.")
        .data(json!({"message_id":m.id,"limit":CAP,"sendblue_hold":true})));
    }
    inbox::reviewed_quiet_hours(tx, t, tx.now)
}

pub(super) async fn submit(
    ctx: &Ctx,
    row: &connection::Connection,
    m: &Message,
    to: &str,
    input: &Value,
    linked: &OnceLock<String>,
) -> Result<Value> {
    let text = input["text"].as_str().filter(|s| *s == m.text).ok_or_else(changed)?;
    let tool = "sendblue.send";
    let key = crate::tools::action_key(tool, input);
    let mut request = input.clone();
    request["message_id"] = json!(m.id);
    let line = api::line(row)?;
    request["from_number"] = json!(line);
    let receipt = ctx
        .external(tool, &key, &format!("Send a Sendblue message to {to}"), request, || async {
            let prepared = ctx.write(|tx| {
                let current = connection::get(tx, ctx.workspace()?, &row.id)?;
                if current.account != row.account || current.config != row.config {
                    return Err(changed());
                }
                let t = inbox::thread(tx, &row.workspace_id, &m.thread_id)?;
                inbox::reminders::guard(tx, &t, m)?;
                gate(ctx, tx, &t, m, to, None)?;
                inbox::guard::last_look(ctx, tx, api::ID, to, m.meta["purpose"].as_str(), None)?;
                let _ = linked.set(inbox::completion::link_send(tx, &t, &m.id, &row.id)?);
                api::prepare(ctx, tx, &current, to, text)
            });
            match prepared {
                Ok(request) => api::post(request, line, to).await,
                Err(e) => Dispatch::Rejected(e),
            }
        })
        .await?;
    Ok(crate::tools::connector_result(&receipt.id, receipt.response.as_ref().unwrap_or(&Value::Null)))
}
