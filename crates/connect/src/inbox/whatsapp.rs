//! A linked phone has no general send verb. The owner reviews a reply to an
//! imported message, then submits that exact review. No queue or caller-supplied key.
mod file;
mod grant;

use super::*;
use crate::{
    adapters::whatsapp_device::{self as device, Bridge, dispatch},
    connection::{self, Connection, ConnectionState},
    content_hash,
};
use chausar_kernel::{
    Code, Ctx, Dispatch, Effect, Facts, MINUTE, Op, Tx, external, new_id, rusqlite::Connection as Db,
    shown::Shown,
};
use file::{WhatsAppAttachment, WhatsAppFileRevision};
use serde_json::json;

const SEND: &str = "inbox.whatsapp_reply";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WhatsAppReply {
    thread_id: String,
    reply_revision: String,
    text: String,
    #[serde(default)]
    attachment: Option<WhatsAppFileRevision>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WhatsAppReview {
    thread_id: String,
    reply_revision: String,
    text: String,
    from: String,
    to: String,
    review: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachment: Option<WhatsAppAttachment>,
}

fn stale() -> Error {
    Error::conflict("Check the latest WhatsApp conversation and linked number, then review the reply again.")
}

struct Target {
    row: Connection,
    from: String,
    to: String,
    incoming: String,
    incoming_at: Ms,
    route: String,
}

fn target(db: &Db, t: &Thread) -> Result<Target> {
    let ws = &t.workspace_id;
    if t.channel != device::ID || t.group_chat || chausar_kernel::hold::is_held(db, ws)? {
        return Err(stale());
    }
    let row = connection::get(db, ws, t.connection_id.as_deref().ok_or_else(stale)?)?;
    if row.connector != device::ID || row.state != ConnectionState::Ready || row.orphaned {
        return Err(device::expired());
    }
    let account = row.account.as_ref().ok_or_else(device::expired)?;
    let linked = connection::cursor(db, &row.id)?.and_then(|c| c["linked_at"].as_i64()).ok_or_else(stale)?;
    // An opaque LID cannot establish a phone number for suppression checks.
    let number = t.external_thread.strip_suffix("@c.us").ok_or_else(stale)?;
    let to = format!("+{number}");
    let from = format!("+{}", account.id);
    if !number.bytes().all(|b| b.is_ascii_digit())
        || chausar_kernel::address::Address::parse(&to, None)?.text() != to
        || from == to
        || routing::recipient(db, t)? != to
    {
        return Err(stale());
    }
    let (incoming, incoming_at): (String, Ms) = db.query_row(
        "SELECT m.external_id, m.sent_at FROM inbox_messages m
         JOIN inbox_seen s ON s.workspace_id=m.workspace_id AND s.message_id=m.id AND s.external_id=m.external_id
         JOIN inbox_threads t ON t.id=m.thread_id AND t.reply_identity=m.identity_id
         WHERE m.workspace_id=? AND m.thread_id=? AND s.source=? AND m.direction='in'
         AND m.sent_at=? AND m.sent_at>? ORDER BY m.rowid DESC LIMIT 1",
        params![ws,t.id,ingest::source(&row),t.last_inbound_at,linked], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?.ok_or_else(stale)?;
    let route = content_hash(&json!([
        ws,
        t.id,
        t.person_id,
        t.external_thread,
        row.id,
        row.account,
        row.config,
        row.belongs_to,
        linked,
        incoming
    ]));
    Ok(Target { row, from, to, incoming, incoming_at, route })
}

// Draft help may use this revision. It never becomes a general inbox.send route.
pub(super) fn route(db: &Db, t: &Thread) -> Result<String> {
    Ok(target(db, t)?.route)
}

fn review_target(db: &Db, t: &Thread, revision: &str) -> Result<Target> {
    let dest = target(db, t)?;
    let (current, block) = assist::review(db, t)?;
    if matches!(block, Some(assist::DraftBlock::NoContact)) {
        return Err(dispatch::stopped());
    }
    if block.is_some() || revision != current {
        return Err(stale());
    }
    Ok(dest)
}

fn check(ctx: &Ctx, db: &Db, ws: &str, i: &WhatsAppReview) -> Result<(Thread, Target)> {
    let t = thread(db, ws, &i.thread_id)?;
    let dest = review_target(db, &t, &i.reply_revision)?;
    grant::check(ctx, db, &dest, i)?;
    if let Some(file) = &i.attachment {
        file.check(ctx, db, ws)?;
    }
    quiet_hours(db, &t, ctx.k.now())?;
    Ok((t, dest))
}

fn quiet_hours(db: &Db, t: &Thread, now: Ms) -> Result<()> {
    let ws = &t.workspace_id;
    let s = settings(db, ws)?;
    if let Some((from, to)) = s.quiet_from.zip(s.quiet_to)
        && (rules::Quiet { from, to }).contains(&timezone(db, ws), now)
        && t.last_inbound_at.is_none_or(|at| now.saturating_sub(at) >= i64::from(s.active_minutes) * MINUTE)
    {
        return Err(Error::new(Code::NotAllowedNow, "Quiet hours are active. Review the reply again later."));
    }
    Ok(())
}

fn pending(db: &Db, ws: &str, scope: &str) -> Result<()> {
    let receipt: Option<String> = db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND state IN ('sending','uncertain')
          AND json_extract(request,'$.scope')=? LIMIT 1",
            params![ws, SEND, scope],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = receipt {
        return Err(external::uncertain(&external::get(db, &id)?));
    }
    Ok(())
}

fn claim(tx: &Tx, t: &Thread, key: &str, i: &WhatsAppReview) -> Result<String> {
    let ws = &t.workspace_id;
    let existing: Option<String> = tx
        .query_row("SELECT id FROM inbox_outbox WHERE workspace_id=? AND key=?", params![ws, key], |r| {
            r.get(0)
        })
        .optional()?;
    let id = if let Some(id) = existing {
        let old = message(tx, ws, &id)?;
        if old.thread_id != t.id || old.text != i.text || old.delivery != Some(OutboxState::Failed) {
            return Err(stale());
        }
        id
    } else {
        let id = new_id("msg");
        let attachments: Vec<_> = i.attachment.iter().map(WhatsAppAttachment::listed).collect();
        tx.execute(
            "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,attachments,sent_at,received_at,meta)
             VALUES(?,?,?,'out','owner',?,?,?,?,?)",
            params![id,ws,t.id,i.text,json!(attachments).to_string(),tx.now,tx.now,json!({"purpose":"reply"}).to_string()],
        )?;
        tx.execute(
            "INSERT INTO inbox_outbox(id,workspace_id,thread_id,state,key,created_at,updated_at) VALUES(?,?,?,'draft',?,?,?)",
            params![id,ws,t.id,key,tx.now,tx.now],
        )?;
        id
    };
    tx.advance::<OutboxMachine>(&id, OutboxEvent::Send, None)?;
    Ok(id)
}

// Dropping the request while waiting for WAHA leaves a durable receipt, but
// the caller no longer runs the normal outbox completion below.
pub(super) fn interrupted(tx: &Tx, ws: &str, receipt: &str) -> Result<()> {
    let id: Option<String> = tx
        .query_row(
            "SELECT o.id FROM receipts r JOIN inbox_outbox o ON o.workspace_id=r.workspace_id AND o.key=r.key
         WHERE r.id=? AND r.workspace_id=? AND r.tool=? AND o.state='sending'
         AND json_extract(r.request,'$.message_id')=o.id AND r.state IN ('uncertain','confirmed','not_done')",
            params![receipt, ws, SEND],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        tx.execute("UPDATE inbox_outbox SET receipt_id=?,error=NULL WHERE id=?", params![receipt, id])?;
        tx.advance::<OutboxMachine>(&id, OutboxEvent::LoseTrack, None)?;
    }
    Ok(())
}

// Report the same outcome on an exact replay, including after a restart or unlink.
fn replay(db: &Db, ws: &str, fingerprint: &str) -> Result<Option<Message>> {
    let previous: Option<String> = db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND json_extract(request,'$.review')=?
                   AND state IN ('confirmed','uncertain','sending') LIMIT 1",
            params![ws, SEND, fingerprint],
            |r| r.get(0),
        )
        .optional()?;
    let Some(receipt) = previous else { return Ok(None) };
    let r = external::get(db, &receipt)?;
    if r.state != external::ReceiptState::Confirmed {
        return Err(external::uncertain(&r));
    }
    let sent = message(db, ws, r.request["message_id"].as_str().ok_or_else(stale)?)?;
    if sent.delivery == Some(OutboxState::Sending) {
        return Err(external::uncertain(&r));
    }
    Ok(Some(sent))
}

async fn send(ctx: Ctx, i: WhatsAppReview) -> Result<Message> {
    device::owner(&ctx)?;
    let ws = ctx.workspace()?;
    let fingerprint = content_hash(&json!(i));
    let previous = |db: &Db| {
        grant::owner(&ctx, db)?;
        replay(db, ws, &fingerprint)
    };
    if let Some(outcome) = ctx.read(previous)? {
        return Ok(outcome);
    }
    let (t, dest) = ctx.read(|db| check(&ctx, db, ws, &i))?;
    let row = &dest.row;
    // The review includes this link. The action survives replacing that link.
    let scope = content_hash(&json!([ingest::source(row), t.external_thread]));
    let action = match &i.attachment {
        Some(file) => json!([scope, dest.incoming, i.text, file]),
        None => json!([scope, dest.incoming, i.text]),
    };
    let key = format!("{SEND}:{}", content_hash(&action));
    let hub = crate::poll::hub(&ctx)?;
    let _chat = hub.refresh_lock(&format!("{SEND}:{ws}:{scope}")).lock_owned().await;
    if let Some(outcome) = ctx.read(previous)? {
        return Ok(outcome);
    }
    ctx.read(|db| pending(db, ws, &scope))?;
    let bridge = Bridge::load(&ctx, row)?.ok_or_else(device::expired)?;
    if let Err(e) = bridge.check_sender(row).await {
        if e.code == Code::AuthRequired {
            connection::mark_problem(&ctx, &row.id, &e.message, true);
        }
        return Err(e);
    }
    ctx.read(|db| {
        check(&ctx, db, ws, &i)?;
        guard::last_look(&ctx, db, device::ID, &i.to, Some("reply"), None)
    })?;
    send::preflight(&ctx, &t, &i.text, None, &json!({"purpose":"reply"}), &i.to, (&row.id, None)).await?;
    let id = ctx.write(|tx| {
        check(&ctx, tx, ws, &i)?;
        claim(tx, &t, &key, &i)
    })?;
    let phone = format!("{}@c.us", row.account.as_ref().ok_or_else(stale)?.id);
    let mut link_guard = None;
    let dispatch_reply = async {
        let history =
            dispatch::History::read(&ctx, &bridge, &phone, &t.external_thread, dest.incoming_at).await;
        // A phone can revoke the link while WAHA reads the chat.
        if let Err(e) = bridge.check_sender(row).await {
            return Dispatch::Rejected(e);
        }
        let history = match history {
            Ok(history) => history,
            Err(e) => return Dispatch::Rejected(e),
        };
        // A chat update can arrive while the final identity request is in flight.
        // Keep both observations so a later read cannot erase an earlier change.
        let latest_history = if history.stop.is_none() {
            match dispatch::History::read(&ctx, &bridge, &phone, &t.external_thread, dest.incoming_at).await {
                Ok(history) => Some(history),
                Err(e) => return Dispatch::Rejected(e),
            }
        } else {
            None
        };
        // Unlink and imports can win while WAHA is answering. Once this lock is
        // held, keep it through the POST and recording its id so echoes dedupe.
        link_guard = Some(hub.sign_in_lock(&row.id).lock_owned().await);
        if let Some(stop) = history.stop.as_ref().or_else(|| latest_history.as_ref()?.stop.as_ref()) {
            let saved = ctx.write(|tx| {
                device::still_linked(tx, row)?;
                let latest = thread(tx, ws, &t.id)?;
                if latest.external_thread != t.external_thread || latest.person_id != t.person_id {
                    return Err(stale());
                }
                ingest::file(tx, row, std::slice::from_ref(stop))?;
                // The id may already have been filed before the sender edited its words.
                if let Some(person) = &latest.person_id {
                    ingest::opt_out(tx, ws, person, "They asked not to be contacted.")?;
                }
                Ok(())
            });
            return Dispatch::Rejected(saved.err().unwrap_or_else(dispatch::stopped));
        }
        let file = match &i.attachment {
            Some(file) => match file.load(&ctx).await {
                Ok(file) => Some(file),
                Err(e) => return Dispatch::Rejected(e),
            },
            None => None,
        };
        let request = bridge.reply(&t.external_thread, &i.text, file.as_ref());
        // One local snapshot with no awaited work before the POST. Local revocation,
        // changes to the reviewed words or route, and an incomplete chat all hold it.
        if let Err(e) = ctx.write(|db| {
            let latest = thread(db, ws, &t.id)?;
            device::still_linked(db, row)?;
            if let Some(person) = &latest.person_id
                && super::person(db, ws, person)?.opted_out_at.is_some()
            {
                return Err(dispatch::stopped());
            }
            assist::check_revision(db, &latest, &i.reply_revision, Some(&id))?;
            quiet_hours(db, &latest, ctx.k.now())?;
            guard::last_look(&ctx, db, device::ID, &i.to, Some("reply"), None)?;
            history.unchanged(db, row, &t.id, &dest.incoming)?;
            if let Some(history) = &latest_history {
                history.unchanged(db, row, &t.id, &dest.incoming)?;
            }
            grant::check(&ctx, db, &dest, &i)?;
            if let Some(file) = &i.attachment {
                file.check(&ctx, db, ws)?;
            }
            Ok(())
        }) {
            return Dispatch::Rejected(e);
        }
        let result = bridge.send_reply(request, &phone, &t.external_thread, &i.text, file.as_ref()).await;
        if let Dispatch::Confirmed(answer) = &result {
            let fresh = ctx.read(|db| Ok(db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM inbox_seen WHERE workspace_id=? AND source=? AND external_id=?)",
                params![ws, ingest::source(row), answer["id"].as_str()], |r| r.get::<_, bool>(0),
            )?));
            if !matches!(fresh, Ok(true)) {
                return Dispatch::Unknown("Check this reply in WhatsApp before writing again.".into());
            }
        }
        result
    };
    let result = ctx
        .external(
            SEND,
            &key,
            "Send one reviewed WhatsApp reply",
            json!({"message_id":id,"scope":scope,"review":fingerprint,"from":i.from,"to":i.to}),
            || dispatch_reply,
        )
        .await;
    ctx.write(|tx| {
        match &result {
            Ok(r) => completion::accepted(
                tx,
                &t,
                &id,
                &row.id,
                Some(&r.id),
                r.response.as_ref().unwrap_or(&Value::Null),
                tx.now,
            )?,
            Err(e) => {
                if e.code == Code::Uncertain && message(tx, ws, &id)?.delivery != Some(OutboxState::Sending) {
                    return Ok(());
                }
                let receipt = e.data.as_ref().and_then(|d| d["receipt_id"].as_str());
                tx.execute(
                    "UPDATE inbox_outbox SET error=?,receipt_id=? WHERE id=?",
                    params![e.message, receipt, id],
                )?;
                let event =
                    if e.code == Code::Uncertain { OutboxEvent::LoseTrack } else { OutboxEvent::Fail };
                tx.advance::<OutboxMachine>(&id, event, Some(&e.message))?;
                if e.code == Code::AuthRequired && device::still_linked(tx, row).is_ok() {
                    connection::record_problem(tx, row, &e.message, true)?;
                }
            }
        }
        Ok(())
    })?;
    drop(link_guard);
    result?;
    ctx.read(|db| message(db, ws, &id))
}

pub(super) fn register(s: &mut Setup) {
    grant::register(s);
    s.ops.add(
        Op::read("inbox.whatsapp_review", "Review a direct WhatsApp reply").ui_only().owner_only(),
        |ctx: Ctx, i: WhatsAppReply| async move {
            device::owner(&ctx)?;
            let ws = ctx.workspace()?;
            if i.text.trim().is_empty() || i.text.chars().count() > 4000 || i.text.contains('\0') {
                return Err(Error::invalid("Write a WhatsApp reply of up to 4,000 characters."));
            }
            ctx.read(|db| {
                grant::owner(&ctx, db)?;
                let t = thread(db, ws, &i.thread_id)?;
                let dest = review_target(db, &t, &i.reply_revision)?;
                let attachment =
                    i.attachment.map(|f| WhatsAppAttachment::review(&ctx, db, ws, f)).transpose()?;
                let mut review = WhatsAppReview {
                    thread_id: t.id,
                    reply_revision: i.reply_revision,
                    text: i.text,
                    from: dest.from.clone(),
                    to: dest.to.clone(),
                    review: String::new(),
                    attachment,
                };
                review.review = grant::issue(&ctx, db, &dest, &review)?;
                Ok(review)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Send, SEND, "Send one reviewed WhatsApp reply")
            .ui_only()
            .owner_only()
            .facts(|v| Facts {
                recipient: v["to"].as_str().map(str::to_owned),
                account: v["from"].as_str().map(str::to_owned),
                object_id: v["thread_id"].as_str().map(str::to_owned),
                connector: Some(device::ID.into()),
                content: Some(content_hash(&json!([v["text"], v["attachment"]]))),
                ..Default::default()
            })
            .shows(|v| {
                let mut shown = vec![
                    Shown::new("To", v["to"].as_str().unwrap_or_default()),
                    Shown::new("From", v["from"].as_str().unwrap_or_default()),
                    Shown::new("Message", v["text"].as_str().unwrap_or_default()),
                ];
                if let Some(file) = v.pointer("/attachment/revision/name").and_then(Value::as_str) {
                    shown.push(Shown::new("Attachment", file));
                }
                shown
            }),
        send,
    );
}
