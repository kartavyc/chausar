//! A reviewed reply to one authenticated personal Feishu or Lark conversation.
use super::*;
use crate::{adapters::lark, connection, content_hash, mcp::restrictions::require_personal};
use chausar_kernel::{
    Code, Ctx, Effect, Facts, Op, Setup, Tx,
    external::{self, Dispatch, ReceiptState},
    new_id,
    rusqlite::Connection as Db,
    shown::Shown,
};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use sha2::Sha256;

pub(super) const SEND: &str = "inbox.lark_reply";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LarkReplyDraft {
    thread_id: String,
    reply_revision: String,
    text: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LarkReview {
    thread_id: String,
    reply_revision: String,
    text: String,
    from: String,
    to: String,
    seal: String,
}

fn changed() -> Error {
    Error::conflict("Check the latest Feishu or Lark conversation and review the reply again.")
}

struct Target {
    row: connection::Connection,
    chat: String,
    incoming: String,
    route: String,
}

fn target(db: &Db, t: &Thread) -> Result<Target> {
    if t.channel != lark::ID || t.group_chat || chausar_kernel::hold::is_held(db, &t.workspace_id)? {
        return Err(changed());
    }
    require_personal(db, &t.workspace_id)?;
    let row = connection::get(db, &t.workspace_id, t.connection_id.as_deref().ok_or_else(changed)?)?;
    if !lark::active(&row) {
        return Err(lark::unavailable());
    }
    let (incoming, chat): (String, String) = db.query_row(
        "SELECT m.external_id, json_extract(m.meta,'$.lark_chat')
         FROM inbox_messages m
         JOIN inbox_seen s ON s.workspace_id=m.workspace_id AND s.message_id=m.id AND s.external_id=m.external_id
         JOIN inbox_identities i ON i.id=m.identity_id AND i.workspace_id=m.workspace_id
         JOIN inbox_threads t ON t.workspace_id=m.workspace_id AND t.id=m.thread_id AND t.reply_identity=i.id
         WHERE m.thread_id=? AND m.workspace_id=? AND m.direction='in' AND s.source=?
         AND i.person_id=t.person_id AND i.channel='lark' AND i.address=?
         AND json_type(m.meta,'$.lark_chat')='text'
         ORDER BY m.received_at DESC, m.rowid DESC LIMIT 1",
        params![t.id, t.workspace_id, ingest::source(&row), lark::peer(&row)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?.ok_or_else(changed)?;
    if !lark::valid_id(&chat, "oc_") || t.external_thread != format!("{}:{chat}", row.id) {
        return Err(changed());
    }
    let route = content_hash(&json!([
        t.workspace_id,
        t.id,
        t.person_id,
        row.id,
        row.account,
        row.config,
        chat,
        incoming
    ]));
    Ok(Target { row, chat, incoming, route })
}

pub(super) fn route(db: &Db, t: &Thread) -> Result<String> {
    Ok(target(db, t)?.route)
}

fn sender(row: &connection::Connection) -> Result<String> {
    let account = row.account.as_ref().ok_or_else(changed)?;
    Ok(format!("{} ({})", account.name, account.id))
}

fn seal(ctx: &Ctx, db: &Db, dest: &Target, revision: &str, text: &str) -> Result<Hmac<Sha256>> {
    let owner = lark::owner_grant(ctx, db)?;
    let (key, revisions) = lark::review_key(ctx, db, &dest.row.id)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key.expose().as_bytes()).expect("HMAC accepts any key");
    mac.update(&serde_json::to_vec(&json!([SEND, dest.route, revision, text, revisions, owner]))?);
    Ok(mac)
}

fn review(ctx: &Ctx, i: LarkReplyDraft) -> Result<LarkReview> {
    lark::owner(ctx)?;
    if !lark::valid_text(&i.text) {
        return Err(Error::invalid("Write a Feishu or Lark reply of up to 4,000 characters."));
    }
    pairing::leave_out(&i.text)?;
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let t = thread(db, ws, &i.thread_id)?;
        let dest = target(db, &t)?;
        let (revision, block) = assist::review(db, &t)?;
        if block.is_some() || i.reply_revision != revision {
            return Err(changed());
        }
        let seal = hex::encode(seal(ctx, db, &dest, &revision, &i.text)?.finalize().into_bytes());
        Ok(LarkReview {
            thread_id: t.id,
            reply_revision: revision,
            text: i.text,
            from: sender(&dest.row)?,
            to: lark::peer(&dest.row).into(),
            seal,
        })
    })
}

fn check(ctx: &Ctx, db: &Db, ws: &str, i: &LarkReview, sending: Option<&str>) -> Result<(Thread, Target)> {
    let t = thread(db, ws, &i.thread_id)?;
    let dest = target(db, &t)?;
    let tag = hex::decode(&i.seal).map_err(|_| changed())?;
    if !lark::valid_text(&i.text)
        || lark::peer(&dest.row) != i.to
        || sender(&dest.row)? != i.from
        || seal(ctx, db, &dest, &i.reply_revision, &i.text)?.verify_slice(&tag).is_err()
    {
        return Err(changed());
    }
    if let Some(id) = sending {
        assist::check_revision(db, &t, &i.reply_revision, Some(id))?;
    } else {
        let (revision, block) = assist::review(db, &t)?;
        if block.is_some() || revision != i.reply_revision {
            return Err(changed());
        }
    }
    reviewed_quiet_hours(db, &t, ctx.k.now())?;
    Ok((t, dest))
}

fn replay(db: &Db, ws: &str, review: &str) -> Result<Option<Message>> {
    let receipt: Option<String> = db
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND json_extract(request,'$.review')=?
         AND state IN ('confirmed','sending','uncertain')",
            params![ws, SEND, review],
            |r| r.get(0),
        )
        .optional()?;
    let Some(receipt) = receipt else { return Ok(None) };
    let r = external::get(db, &receipt)?;
    if r.state != ReceiptState::Confirmed {
        return Err(external::uncertain(&r));
    }
    let sent = message(db, ws, r.request["message_id"].as_str().ok_or_else(changed)?)?;
    if sent.delivery == Some(OutboxState::Sending) {
        return Err(external::uncertain(&r));
    }
    Ok(Some(sent))
}

fn claim(tx: &Tx, t: &Thread, i: &LarkReview, key: &str, scope: &str, incoming: &str) -> Result<String> {
    let ws = &t.workspace_id;
    let pending: Option<String> = tx
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND state IN ('sending','uncertain')
         AND json_extract(request,'$.scope')=? LIMIT 1",
            params![ws, SEND, scope],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = pending {
        return Err(external::uncertain(&external::get(tx, &id)?));
    }
    let existing: Option<String> = tx
        .query_row("SELECT id FROM inbox_outbox WHERE workspace_id=? AND key=?", params![ws, key], |r| {
            r.get(0)
        })
        .optional()?;
    let id = if let Some(id) = existing {
        let previous = message(tx, ws, &id)?;
        if previous.thread_id != t.id
            || previous.text != i.text
            || previous.delivery != Some(OutboxState::Failed)
        {
            return Err(changed());
        }
        id
    } else {
        let id = new_id("msg");
        tx.execute(
            "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,attachments,sent_at,received_at,meta)
             VALUES(?,?,?,'out','owner',?,'[]',?,?,?)",
            params![id,ws,t.id,i.text,tx.now,tx.now,json!({"purpose":"reply","lark_reply_to":incoming}).to_string()],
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

async fn reply(ctx: Ctx, i: LarkReview) -> Result<Message> {
    lark::owner(&ctx)?;
    let ws = ctx.workspace()?;
    let previous = |db: &Db| {
        require_personal(db, ws)?;
        let owner = lark::owner_grant(&ctx, db)?;
        let fingerprint = content_hash(&json!([i, owner]));
        let outcome = replay(db, ws, &fingerprint)?;
        Ok((fingerprint, outcome))
    };
    if let Some(outcome) = ctx.read(previous)?.1 {
        return Ok(outcome);
    }
    let dest = ctx.read(|db| target(db, &thread(db, ws, &i.thread_id)?))?;
    let hub = crate::poll::hub(&ctx)?;
    let scope = content_hash(&json!([ingest::source(&dest.row), lark::peer(&dest.row)]));
    let _chat = hub.refresh_lock(&format!("{SEND}:{ws}:{scope}")).lock_owned().await;
    let (fingerprint, outcome) = ctx.read(previous)?;
    if let Some(outcome) = outcome {
        return Ok(outcome);
    }
    let (t, dest) = ctx.read(|db| check(&ctx, db, ws, &i, None))?;
    let row = &dest.row;
    let hash = content_hash(&json!([scope, dest.incoming, i.text]));
    let key = format!("{SEND}:{hash}");
    send::preflight(&ctx, &t, &i.text, None, &json!({"purpose":"reply"}), &i.to, (&row.id, None)).await?;
    ctx.read(|db| check(&ctx, db, ws, &i, None))?;
    // Policy, device grants and credentials can change while the provider verifies the bot.
    let conn = hub.conn(&ctx, row.clone())?;
    let token = lark::checked_token(&conn).await;
    let _account = hub.sign_in_lock(&row.id).lock_owned().await;
    ctx.read(|db| check(&ctx, db, ws, &i, None))?;
    let token = match token {
        Ok(token) => token,
        Err(e) => {
            if e.code == Code::AuthRequired {
                connection::mark_problem(&ctx, &row.id, &e.message, true);
            }
            return Err(e);
        }
    };
    let id = ctx.write(|tx| {
        check(&ctx, tx, ws, &i, None)?;
        claim(tx, &t, &i, &key, &scope, &dest.incoming)
    })?;
    let result = ctx
        .external(
            SEND,
            &key,
            "Send one reviewed Feishu or Lark reply",
            json!({"message_id":id,"scope":scope,"review":fingerprint,"from":i.from,"to":i.to}),
            || async {
                if let Err(e) = ctx.read(|db| {
                    check(&ctx, db, ws, &i, Some(&id))?;
                    guard::last_look(&ctx, db, lark::ID, &i.to, Some("reply"), None)
                }) {
                    return Dispatch::Rejected(e);
                }
                lark::send(&conn, &token, &i.to, &dest.chat, &i.text, &hash[..48]).await
            },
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
                if message(tx, ws, &id)?.delivery != Some(OutboxState::Sending) {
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
                if e.code == Code::AuthRequired {
                    let current = connection::get(tx, ws, &row.id)?;
                    if lark::active(&current) {
                        connection::record_problem(tx, &current, &e.message, true)?;
                    }
                }
            }
        }
        Ok(())
    })?;
    result?;
    ctx.read(|db| message(db, ws, &id))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.lark_review", "Review a direct Feishu or Lark reply").ui_only(),
        |ctx: Ctx, i: LarkReplyDraft| async move { review(&ctx, i) },
    );
    s.ops.add(
        Op::new(Effect::Send, SEND, "Send one reviewed Feishu or Lark reply")
            .ui_only()
            .facts(|v| Facts {
                recipient: v["to"].as_str().map(str::to_owned),
                account: v["from"].as_str().map(str::to_owned),
                object_id: v["thread_id"].as_str().map(str::to_owned),
                connector: Some(lark::ID.into()),
                content: Some(content_hash(&v["text"])),
                ..Default::default()
            })
            .shows(|v| {
                vec![
                    Shown::new("To", v["to"].as_str().unwrap_or_default()),
                    Shown::new("From", v["from"].as_str().unwrap_or_default()),
                    Shown::new("Message", v["text"].as_str().unwrap_or_default()),
                ]
            }),
        reply,
    );
}
