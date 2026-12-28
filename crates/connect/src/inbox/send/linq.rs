//! One reviewed text to the authenticated peer on the original connection.
use super::*;
use crate::{adapters::linq as api, connection, inbox};
use chausar_kernel::{Dispatch, Tx, rusqlite::Connection as Db};

pub(in crate::inbox) fn route(db: &Db, t: &Thread, to: &str) -> Result<String> {
    let row = connection::get(db, &t.workspace_id, t.connection_id.as_deref().ok_or_else(api::changed)?)?;
    let line = api::line(&row)?;
    let agent = api::agent(db, &row)?;
    if t.group_chat
        || t.assigned_agent.as_deref() != Some(agent)
        || to == line
        || !row.config["linq_revision"].is_string()
    {
        return Err(api::changed());
    }
    let verified: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_messages m
         JOIN inbox_seen s ON s.message_id=m.id AND s.workspace_id=m.workspace_id AND s.external_id=m.external_id
         JOIN inbox_identities i ON i.id=m.identity_id AND i.workspace_id=m.workspace_id
         JOIN inbox_threads t ON t.id=m.thread_id AND t.workspace_id=m.workspace_id AND t.reply_identity=i.id
         WHERE m.workspace_id=? AND m.thread_id=? AND m.direction='in' AND s.source=?
           AND i.person_id=t.person_id AND i.channel='linq' AND i.address=?
           AND json_extract(m.meta,'$.linq_chat')=t.external_thread)",
        params![t.workspace_id, t.id, inbox::ingest::source(&row), to],
        |r| r.get(0),
    )?;
    if !verified {
        return Err(api::changed());
    }
    Ok(crate::content_hash(&json!([
        t.workspace_id,
        t.id,
        t.person_id,
        t.external_thread,
        row.id,
        row.config,
        to
    ])))
}

pub(super) fn draft(ctx: &Ctx, t: &Thread, i: &SendInput) -> Result<()> {
    api::owner(ctx)?;
    if i.route.is_none()
        || i.reply_revision.is_none()
        || i.channel.as_ref().is_some_and(|s| s != api::ID)
        || i.to.as_ref().is_some_and(|to| recipient(ctx, t).as_ref().ok() != Some(to))
        || i.subject.is_some()
        || i.template.is_some()
        || i.purpose.as_deref().is_some_and(|s| s != "reply")
    {
        return Err(api::changed());
    }
    let text = i.text.as_deref().unwrap_or_default();
    if text.contains('\0') || text.encode_utf16().count() > 670 {
        return Err(Error::invalid("Shorten this Linq reply to 670 characters. Some emoji count as two."));
    }
    ctx.read(|db| api::private(&ctx.k, db, &t.workspace_id))
}

pub(super) fn gate(
    ctx: &Ctx,
    tx: &Tx,
    t: &Thread,
    m: &Message,
    to: &str,
    stamp: Option<&mut Value>,
) -> Result<()> {
    api::owner(ctx)?;
    api::private(&ctx.k, tx, &t.workspace_id)?;
    inbox::routing::verify(tx, t, m)?;
    let ws = &t.workspace_id;
    let row = connection::get(tx, ws, t.connection_id.as_deref().ok_or_else(api::changed)?)?;
    let line = api::line(&row)?;
    if inbox::routing::recipient(tx, t)? != to
        || m.meta["purpose"] != "reply"
        || !m.meta["reply_revision"].is_string()
        || m.external_id.is_some()
        || m.text.trim().is_empty()
        || m.text.encode_utf16().count() > 670
        || t.state != inbox::ThreadState::Open
    {
        return Err(api::changed());
    }
    let person = inbox::person(tx, ws, t.person_id.as_deref().ok_or_else(api::changed)?)?;
    if person.opted_out_at.is_some() || person.asked_forgotten {
        return Err(Error::new(Code::Denied, "They asked not to be contacted. Nothing was sent."));
    }
    // Include earlier connections to the same line, including workspace imports.
    let pending: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_outbox o JOIN inbox_messages m ON m.id=o.id AND m.workspace_id=o.workspace_id
         WHERE o.workspace_id=? AND o.id<>? AND o.state IN ('sending','uncertain')
           AND json_extract(m.meta,'$.linq_line')=? AND json_extract(m.meta,'$.linq_to')=?)",
        params![ws, m.id, line, to],
        |r| r.get(0),
    )?;
    if pending {
        return Err(uncertain());
    }
    if let Some(meta) = stamp {
        meta["linq_line"] = json!(line);
        meta["linq_to"] = json!(to);
        let incoming: String = tx.query_row(
            "SELECT external_id FROM inbox_messages WHERE workspace_id=? AND thread_id=?
             AND direction='in' ORDER BY received_at DESC,rowid DESC LIMIT 1",
            params![ws, t.id],
            |r| r.get(0),
        )?;
        meta["linq_reply_to"] = json!(incoming);
    }
    inbox::reviewed_quiet_hours(tx, t, tx.now)
}

pub(super) fn uncertain() -> Error {
    Error::new(
        Code::Uncertain,
        "Check the conversation in Linq and settle the receipt in Activity before sending again.",
    )
}

pub(super) async fn submit(
    ctx: &Ctx,
    row: &connection::Connection,
    m: &Message,
    to: &str,
    input: &Value,
    linked: &OnceLock<String>,
) -> Result<Value> {
    let line = api::line(row)?;
    let chat = input["thread"].as_str().ok_or_else(api::changed)?;
    if input["text"] != m.text || input.get("attachments").is_some() || input.get("template").is_some() {
        return Err(api::changed());
    }
    let tool = "linq.send";
    let key = crate::tools::action_key(tool, input);
    let mut request = input.clone();
    request["message_id"] = json!(m.id);
    request["from_number"] = json!(line);
    let receipt = ctx
        .external(tool, &key, &format!("Send a Linq message to {to}"), request, || async {
            let check = |tx: &Tx| {
                let t = inbox::thread(tx, &row.workspace_id, &m.thread_id)?;
                let current = connection::get(tx, ctx.workspace()?, &row.id)?;
                if current.config != row.config
                    || current.account != row.account
                    || t.connection_id.as_ref() != Some(&row.id)
                    || t.external_thread != chat
                {
                    return Err(api::changed());
                }
                gate(ctx, tx, &t, m, to, None)?;
                inbox::guard::last_look(ctx, tx, api::ID, to, Some("reply"), None)?;
                Ok(t)
            };
            let prepared = ctx.write(|tx| {
                let t = check(tx)?;
                let _ = linked.set(inbox::completion::link_send(tx, &t, &m.id, &row.id)?);
                api::prepare(ctx, tx, row, chat, &m.text, &m.id)
            });
            let (read, send) = match prepared {
                Ok(requests) => requests,
                Err(e) => return Dispatch::Rejected(e),
            };
            if let Err(e) = api::verify_chat(read, chat, line, to).await {
                return Dispatch::Rejected(e);
            }
            if let Err(e) = ctx.write(check) {
                return Dispatch::Rejected(e);
            }
            api::post(send, chat).await
        })
        .await?;
    Ok(crate::tools::connector_result(&receipt.id, receipt.response.as_ref().unwrap_or(&Value::Null)))
}
