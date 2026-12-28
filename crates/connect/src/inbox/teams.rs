//! Only the owner can review and send a reply to a message filed by Teams sync.

mod edits;
pub(super) use edits::file_edit;

use super::*;
use crate::{
    adapters::teams::{self, Graph, ID},
    connection::{self, Connection, ConnectionState},
    content_hash,
    poll::teams::{Enrollment, enrollment},
};
use chausar_kernel::{
    Code, Ctx, Dispatch, Effect, Facts, MINUTE, Op, external, kernel::OwnerDevices, shown::Shown,
};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::json;
use std::sync::LazyLock;

pub(super) const SEND: &str = "inbox.teams_reply";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamsReply {
    thread_id: String,
    reply_revision: String,
    text: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamsReview {
    thread_id: String,
    reply_revision: String,
    text: String,
    from: String,
    to: String,
    recipient: String,
    expires_at: Ms,
    proof: String,
}

struct Target {
    row: Connection,
    on: Enrollment,
    message: String,
    evidence: String,
    peer: String,
    from: String,
    recipient: String,
}

fn target(db: &rusqlite::Connection, t: &Thread) -> Result<Target> {
    let ws = &t.workspace_id;
    if t.channel != ID || t.group_chat || chausar_kernel::hold::is_held(db, ws)? {
        return Err(teams::changed());
    }
    crate::mcp::restrictions::require_personal(db, ws)?;
    let row = connection::get(db, ws, t.connection_id.as_deref().ok_or_else(teams::changed)?)?;
    if row.state != ConnectionState::Ready || !connection::free(&row) {
        return Err(teams::auth());
    }
    let on = enrollment(connection::cursor(db, &row.id)?, &row).ok_or_else(teams::changed)?;
    let account = row.account.as_ref().ok_or_else(teams::auth)?;
    let from = account.email.clone().ok_or_else(teams::auth)?;
    let (message, evidence, peer, name) = db.query_row(
        "SELECT m.external_id, json_extract(m.meta,'$.teams_message'), i.address, i.name
         FROM inbox_messages m
         JOIN inbox_seen s ON s.workspace_id=m.workspace_id AND s.message_id=m.id AND s.external_id=m.external_id
         JOIN inbox_threads t ON t.id=m.thread_id AND t.reply_identity=m.identity_id
         JOIN inbox_identities i ON i.id=m.identity_id AND i.workspace_id=m.workspace_id AND i.person_id=t.person_id
         WHERE m.workspace_id=? AND m.thread_id=? AND s.source=? AND m.direction='in'
           AND i.channel=? AND m.sent_at=? AND m.sent_at>? AND json_extract(m.meta,'$.teams_enrollment')=?
         ORDER BY m.rowid DESC LIMIT 1",
        params![ws,t.id,ingest::source(&row),ID,t.last_inbound_at,on.after,on.id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)),
    ).optional()?.ok_or_else(teams::changed)?;
    if peer == on.account {
        return Err(teams::changed());
    }
    let recipient = name.unwrap_or_else(|| peer.clone());
    Ok(Target { row, on, message, evidence, peer, from, recipient })
}

impl Target {
    fn route(&self, t: &Thread) -> String {
        content_hash(&json!([
            t.id,
            t.person_id,
            t.external_thread,
            self.row.id,
            self.row.config,
            self.on.id,
            self.on.account,
            self.message,
            self.evidence,
            self.peer
        ]))
    }

    fn scope(&self, t: &Thread) -> String {
        // A replacement connection must not bypass an uncertain reply.
        content_hash(&json!([self.on.account, t.external_thread]))
    }
}

pub(super) fn route(db: &rusqlite::Connection, t: &Thread) -> Result<String> {
    Ok(target(db, t)?.route(t))
}

fn owner_grant(ctx: &Ctx, db: &rusqlite::Connection) -> Result<Option<String>> {
    teams::owner(ctx)?;
    if !ctx.is_paired() {
        return Ok(None);
    }
    // An authenticated call can outlast its paired device's owner grant.
    let denied = teams::owner_required;
    let id = ctx.protected_device().ok_or_else(denied)?;
    let owners = ctx.k.ext::<OwnerDevices>().ok_or_else(denied)?;
    Ok(Some((owners.0)(db, id)?.ok_or_else(denied)?.grant))
}

/// A receipt key lasts across restarts. A review, by contrast, asks for
/// another look after a restart or ten minutes.
fn proof(ws: &str, i: &TeamsReview, route: &str, owner: Option<&str>) -> Hmac<sha2::Sha256> {
    static KEY: LazyLock<[u8; 32]> = LazyLock::new(rand::random);
    let mut digest = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(KEY.as_slice()).expect("review key");
    digest.update(
        json!([
            ws,
            owner,
            route,
            i.thread_id,
            i.reply_revision,
            i.text,
            i.from,
            i.to,
            i.recipient,
            i.expires_at
        ])
        .to_string()
        .as_bytes(),
    );
    digest
}

fn review(ctx: &Ctx, i: TeamsReply) -> Result<TeamsReview> {
    teams::owner(ctx)?;
    if i.text.trim().is_empty() || i.text.chars().count() > 4000 || i.text.contains('\0') {
        return Err(Error::invalid("Write a Teams reply of up to 4,000 characters."));
    }
    pairing::leave_out(&i.text)?;
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let owner = owner_grant(ctx, db)?;
        let t = thread(db, ws, &i.thread_id)?;
        let dest = target(db, &t)?;
        let (revision, block) = assist::review(db, &t)?;
        if block.is_some() || revision != i.reply_revision {
            return Err(teams::changed());
        }
        let route = dest.route(&t);
        let mut out = TeamsReview {
            thread_id: t.id,
            reply_revision: revision,
            text: i.text.trim().into(),
            from: dest.from,
            to: dest.peer,
            recipient: dest.recipient,
            expires_at: ctx.k.now() + 10 * MINUTE,
            proof: String::new(),
        };
        out.proof = hex::encode(proof(ws, &out, &route, owner.as_deref()).finalize().into_bytes());
        Ok(out)
    })
}

fn check(
    ctx: &Ctx,
    db: &rusqlite::Connection,
    ws: &str,
    i: &TeamsReview,
    sending: Option<&str>,
) -> Result<(Thread, Target)> {
    let owner = owner_grant(ctx, db)?;
    let now = ctx.k.now();
    let t = thread(db, ws, &i.thread_id)?;
    let dest = target(db, &t)?;
    if i.expires_at <= now
        || i.proof.len() != 64
        || !hex::decode(&i.proof)
            .is_ok_and(|bytes| proof(ws, i, &dest.route(&t), owner.as_deref()).verify_slice(&bytes).is_ok())
        || dest.from != i.from
        || dest.peer != i.to
    {
        return Err(teams::changed());
    }
    if let Some(id) = sending {
        assist::check_revision(db, &t, &i.reply_revision, Some(id))?;
    } else {
        let (revision, block) = assist::review(db, &t)?;
        if block.is_some() || revision != i.reply_revision {
            return Err(teams::changed());
        }
    }
    let s = settings(db, ws)?;
    if let Some((from, to)) = s.quiet_from.zip(s.quiet_to)
        && (rules::Quiet { from, to }).contains(&timezone(db, ws), now)
        && t.last_inbound_at.is_none_or(|at| now.saturating_sub(at) >= i64::from(s.active_minutes) * MINUTE)
    {
        return Err(Error::new(Code::NotAllowedNow, "Quiet hours are active. Review the reply again later."));
    }
    Ok((t, dest))
}

fn pending(db: &rusqlite::Connection, ws: &str, scope: &str) -> Result<()> {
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

async fn send(ctx: Ctx, i: TeamsReview) -> Result<Message> {
    teams::owner(&ctx)?;
    let ws = ctx.workspace()?;
    let (t, dest) = ctx.read(|db| check(&ctx, db, ws, &i, None))?;
    let scope = dest.scope(&t);
    let key = format!("{SEND}:{}", content_hash(&json!([scope, dest.message, i.text])));
    let hub = crate::poll::hub(&ctx)?;
    let _chat = hub.refresh_lock(&format!("{SEND}:{ws}:{scope}")).lock_owned().await;
    ctx.read(|db| {
        check(&ctx, db, ws, &i, None)?;
        pending(db, ws, &scope)
    })?;
    let conn = hub.conn(&ctx, dest.row.clone())?;
    let graph = Graph::open(&conn).await?;
    let who = graph.verify_account().await?;
    if who.email.as_deref() != Some(&i.from) {
        return Err(teams::changed());
    }
    let purpose = json!({"purpose":"reply"});
    send::preflight(&ctx, &t, &i.text, None, &purpose, &dest.peer, (&dest.row.id, None)).await?;
    let chat = graph.direct_chat(&who.id, &t.external_thread, &dest.peer).await?;
    let id = ctx.write(|tx| {
        check(&ctx, tx, ws, &i, None)?;
        completion::claim_reviewed(tx, &t, &key, &i.text, &[])
    })?;
    let mut link_guard = None;
    let request = async {
        // A device revoke, pause, repair or disconnect can win while provider reads are in flight.
        link_guard = Some(hub.sign_in_lock(&dest.row.id).lock_owned().await);
        let recheck = async {
            let (_, current) = ctx.read(|db| check(&ctx, db, ws, &i, Some(&id)))?;
            let latest = graph.latest(&chat, &current.on.id).await?;
            // A recent opt-out can be an edit to a message older than the reviewed reply target.
            if let Some(stop) = graph.recent_opt_out(&chat, &current.on).await? {
                ctx.write(|tx| {
                    let (_, current) = check(&ctx, tx, ws, &i, Some(&id))?;
                    ingest::file_poll(tx, &current.row, &[stop])?;
                    Ok(())
                })?;
                return Err(teams::changed());
            }
            if latest.external_id != dest.message || latest.meta["teams_message"] != dest.evidence {
                return Err(teams::changed());
            }
            ctx.read(|db| {
                check(&ctx, db, ws, &i, Some(&id))?;
                guard::last_look(&ctx, db, ID, &dest.peer, Some("reply"), None)
            })
        };
        if let Err(e) = recheck.await {
            return Dispatch::Rejected(e);
        }
        graph.send_reply(&t.external_thread, &i.text).await
    };
    let result = ctx
        .external(
            SEND,
            &key,
            "Send one reviewed Microsoft Teams reply",
            json!({"message_id":id,"scope":scope,"from":i.from,"to":dest.peer}),
            || request,
        )
        .await;
    ctx.write(|tx| {
        match &result {
            Ok(r) => completion::accepted(
                tx,
                &t,
                &id,
                &dest.row.id,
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
            }
        }
        Ok(())
    })?;
    drop(link_guard);
    result?;
    ctx.read(|db| message(db, ws, &id))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.teams_review", "Review a one-to-one Microsoft Teams reply").ui_only().owner_only(),
        |ctx: Ctx, i: TeamsReply| async move { review(&ctx, i) },
    );
    s.ops.add(
        Op::new(Effect::Send, SEND, "Send one reviewed Microsoft Teams reply")
            .ui_only()
            .facts(|v| Facts {
                recipient: v["to"].as_str().map(str::to_owned),
                account: v["from"].as_str().map(str::to_owned),
                object_id: v["thread_id"].as_str().map(str::to_owned),
                connector: Some(ID.into()),
                content: Some(content_hash(&v["text"])),
                ..Default::default()
            })
            .shows(|v| {
                vec![
                    Shown::new("To", v["recipient"].as_str().unwrap_or_default()),
                    Shown::new("From", v["from"].as_str().unwrap_or_default()),
                    Shown::new("Message", v["text"].as_str().unwrap_or_default()),
                ]
            }),
        send,
    );
}
