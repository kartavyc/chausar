//! Repair a lost send response. A search hit alone is not proof, and no hit
//! cannot distinguish a failed send from Gmail still indexing the message.
use super::{Direction, Message, OutboxState, Thread, completion, message, routing, thread};
use crate::{
    adapters::google::gmail_get,
    connection::{self, Connection, ConnectionState},
    connector::Conn,
    hub::Hub,
};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Ms, Result,
    external::{self, ReceiptState},
    rusqlite::{Connection as Db, params},
};
use serde_json::{Value, json};

fn changed() -> Error {
    Error::conflict(
        "The original Gmail account or receipt is unavailable. Check Sent in that account before writing again.",
    )
}
fn inconclusive() -> Error {
    Error::new(
        Code::Uncertain,
        "Gmail has not confirmed this exact message. Wait and check Sent again. Nothing was resent.",
    )
}

struct Target {
    account: Connection,
    email: String,
    thread: Thread,
    receipt: String,
    at: Ms,
    rfc: String,
    version: String,
}

// Never resolve an unpinned account, including a sole replacement account.
// Check these bindings on the way in, between reads, and under the final write.
fn target(db: &Db, ws: &str, m: &Message) -> Result<Target> {
    let t = thread(db, ws, &m.thread_id)?;
    if t.channel != "gmail" || m.direction != Direction::Out || m.delivery != Some(OutboxState::Uncertain) {
        return Err(changed());
    }
    let id = t.connection_id.as_deref().ok_or_else(changed)?;
    let row = connection::get(db, ws, id).map_err(|_| changed())?;
    let who = row.account.as_ref().ok_or_else(changed)?;
    if row.connector != "gmail" || row.state != ConnectionState::Ready || row.orphaned || who.id.is_empty() {
        return Err(changed());
    }
    let addr = who.email.as_deref().ok_or_else(changed)?;
    let domain = addr.rsplit_once('@').map(|(_, s)| s).ok_or_else(changed)?;
    if domain.is_empty()
        || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        || !m.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(changed());
    }
    let route = m.meta["reply_route"].as_str().ok_or_else(changed)?;
    routing::check(db, &t, Some(route)).map_err(|_| changed())?;
    let rfc = format!("<{}@{}>", m.id, domain);
    let receipt = external::get(db, m.receipt_id.as_deref().ok_or_else(changed)?).map_err(|_| changed())?;
    if receipt.workspace_id.as_deref() != Some(ws)
        || receipt.tool != "gmail.send"
        || receipt.key != format!("gmail.send:inbox:{id}:{}", m.id)
        || receipt.state != ReceiptState::Uncertain
        || receipt.request["message_id"] != rfc
        || m.meta["message_id"] != rfc
    {
        return Err(changed());
    }
    let version = crate::content_hash(&json!([
        route,
        row.updated_at,
        row.config,
        row.belongs_to,
        t.external_thread,
        receipt.id,
        receipt.attempts,
        receipt.updated_at,
        rfc
    ]));
    Ok(Target {
        email: addr.into(),
        account: row,
        thread: t,
        receipt: receipt.id,
        at: receipt.created_at,
        rfc,
        version,
    })
}

fn provider_id(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        !s.is_empty()
            && s.len() <= 256
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}
fn failure(e: Error) -> Error {
    match e.code {
        Code::AuthRequired => changed(),
        Code::NotFound => inconclusive(),
        Code::RateLimited => Error::new(Code::RateLimited, "Gmail needs a pause. Check Sent again later."),
        _ => Error::unavailable("Could not check Gmail. Nothing was resent."),
    }
}

async fn evidence(c: &Conn, t: &Target, verify: impl Fn() -> Result<()>) -> Result<Value> {
    let profile = gmail_get(c, "profile", &[("fields", "emailAddress".into())]).await.map_err(failure)?;
    if !profile["emailAddress"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(&t.email)) {
        return Err(changed());
    }
    verify()?;
    let result = gmail_get(
        c,
        "messages",
        &[
            ("q", format!("in:sent rfc822msgid:{}", t.rfc.trim_matches(['<', '>']))),
            ("labelIds", "SENT".into()),
            ("maxResults", "2".into()),
            ("fields", "messages(id,threadId),nextPageToken".into()),
        ],
    )
    .await
    .map_err(failure)?;
    let [one] = result["messages"].as_array().map(Vec::as_slice).unwrap_or_default() else {
        return Err(inconclusive());
    };
    if !result["nextPageToken"].is_null() {
        return Err(inconclusive());
    }
    let id = provider_id(&one["id"]).ok_or_else(inconclusive)?;
    let th = provider_id(&one["threadId"]).ok_or_else(inconclusive)?;
    verify()?;
    // No recipient, subject, content or attachment is requested or inspected.
    let item = gmail_get(
        c,
        &format!("messages/{id}"),
        &[
            ("format", "metadata".into()),
            ("metadataHeaders", "Message-ID".into()),
            ("fields", "id,threadId,labelIds,payload(headers)".into()),
        ],
    )
    .await
    .map_err(failure)?;
    let labels = item["labelIds"].as_array().ok_or_else(inconclusive)?;
    let mut headers = item["payload"]["headers"]
        .as_array()
        .ok_or_else(inconclusive)?
        .iter()
        .filter(|h| h["name"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("Message-ID")));
    if item["id"] != id
        || item["threadId"] != th
        || !labels.iter().any(|l| l == "SENT")
        || labels.iter().any(|l| l == "DRAFT")
        || headers.next().and_then(|h| h["value"].as_str()).map(str::trim) != Some(&t.rfc)
        || headers.next().is_some()
    {
        return Err(inconclusive());
    }
    Ok(json!({"id":id,"thread":th}))
}

pub(super) async fn check(c: &Ctx, id: &str) -> Result<Message> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can check Gmail Sent."));
    }
    let ws = c.workspace()?;
    let hub = c.k.ext::<Hub>().ok_or_else(changed)?;
    let _guard = hub
        .refresh_lock(&format!("gmail-sent:{ws}:{id}"))
        .try_lock_owned()
        .map_err(|_| Error::conflict("This email is already being checked."))?;
    let m = c.read(|db| message(db, ws, id))?;
    if m.delivery != Some(OutboxState::Uncertain) {
        return Ok(m);
    }
    let saved = c.read(|db| target(db, ws, &m))?;
    let verify = |db: &Db| {
        let current = target(db, ws, &message(db, ws, id)?)?;
        if current.version != saved.version {
            return Err(changed());
        }
        Ok(())
    };
    let conn = hub.conn(c, saved.account.clone()).map_err(|_| changed())?;
    let mut answer = evidence(&conn, &saved, || c.read(verify)).await?;
    c.write(|tx| {
        verify(tx)?;
        // A reply can have created a different local conversation while the
        // send was uncertain. Do not replace it or move anyone's messages.
        let occupied: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_threads WHERE workspace_id=?
             AND channel='gmail' AND connection_id=? AND external_thread=? AND id!=?)",
            params![ws, saved.account.id, answer["thread"].as_str(), saved.thread.id],
            |r| r.get(0),
        )?;
        if occupied {
            answer["thread"] = Value::Null;
        }
        external::settle(tx, &saved.receipt, true, Some("matched Message-ID in Gmail Sent"))?;
        tx.execute(
            "UPDATE receipts SET response=?,error=NULL WHERE id=?",
            params![answer.to_string(), saved.receipt],
        )?;
        completion::accepted(
            tx,
            &saved.thread,
            id,
            &saved.account.id,
            Some(&saved.receipt),
            &answer,
            saved.at,
        )?;
        message(tx, ws, id)
    })
}
