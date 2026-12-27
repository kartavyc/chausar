//! Only move mail filed from this account's INBOX. A UID is meaningful only
//! within that mailbox and UIDVALIDITY. Never emulate MOVE with EXPUNGE.
use super::*;
use crate::{connection::Connection, inbox, who};
use chausar_kernel::{
    Ctx, Dispatch, Facts,
    rusqlite::{OptionalExtension, params},
    shown::Shown,
};
use std::collections::BTreeMap;

mod check;
use check::{execute, prepare};

#[derive(Deserialize, JsonSchema)]
pub struct Move {
    /// Chausar message IDs from inbox.thread, all received by the same IMAP account.
    message_ids: Vec<String>,
    /// Existing IMAP folder name, as supplied by the server.
    destination: String,
}

const LIMIT: usize = 25;

#[derive(serde::Serialize)]
struct Item {
    id: String,
    rfc: String,
    subject: Option<String>,
}

#[derive(serde::Serialize)]
struct Plan {
    mailbox: String,
    destination: String,
    validity: u32,
    items: BTreeMap<u32, Item>,
}

fn changed() -> Error {
    Error::conflict("The account or the messages in Inbox changed. Check them before moving anything.")
}

fn number(s: &str) -> Option<u32> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn plan(ctx: &Ctx, row: &Connection, input: &Move) -> Result<Plan> {
    email::sender(row)?;
    let dest = &input.destination;
    if dest.is_empty()
        || dest.trim() != dest
        || dest.eq_ignore_ascii_case("INBOX")
        || dest.len() > 512
        || !dest.is_ascii()
        || dest.chars().any(char::is_control)
    {
        return Err(Error::invalid("Choose an existing mail folder other than Inbox."));
    }
    if !(1..=LIMIT).contains(&input.message_ids.len()) {
        return Err(Error::invalid("Choose between 1 and 25 received emails to move."));
    }
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let mut p = Plan {
            mailbox: email::binding(row),
            destination: dest.clone(),
            validity: 0,
            items: BTreeMap::new(),
        };
        for id in &input.message_ids {
            let msg = inbox::message(db, ws, id)?;
            let thread = inbox::thread(db, ws, &msg.thread_id)?;
            if row.connector != "mail"
                || thread.channel != "mail"
                || row.orphaned
                || !crate::connection::works(row)
                || msg.direction != inbox::Direction::In
                || thread.connection_id.as_deref() != Some(&row.id)
            {
                return Err(changed());
            }
            let (v, uid) = msg.external_id.as_deref().and_then(|s| s.split_once(':')).ok_or_else(changed)?;
            let (v, uid) = (number(v).ok_or_else(changed)?, number(uid).ok_or_else(changed)?);
            let rfc = email::search_id(msg.meta["message_id"].as_str().ok_or_else(changed)?)?;
            let item = Item { id: id.clone(), rfc, subject: msg.subject };
            if (p.validity != 0 && p.validity != v) || p.items.insert(uid, item).is_some() {
                return Err(changed());
            }
            p.validity = v;
        }
        Ok(p)
    })
}

impl Plan {
    fn digest(&self) -> String {
        crate::content_hash(&json!(self))
    }

    fn facts(&self, row: &Connection) -> Facts {
        let account = who::account_name(row);
        let folder = &self.destination;
        let mut shown = vec![Shown::new("Account", &account), Shown::new("Destination folder", folder)];
        for item in self.items.values() {
            shown.push(Shown::new(
                "Email in Inbox",
                [&item.id, &item.rfc, item.subject.as_deref().unwrap_or_default()].join("\n"),
            ));
        }
        Facts {
            summary: Some(format!("Move emails from Inbox to {folder} in {account}")),
            account: Some(account),
            connector: Some("mail".into()),
            content: Some(self.digest()),
            shown,
            ..Facts::default()
        }
    }
}

pub(crate) fn review(ctx: &Ctx, input: &Value) -> Result<Facts> {
    let row = match input.get("connection_id").and_then(Value::as_str) {
        Some(id) => who::account(ctx, id),
        None => who::only_account(ctx, "mail"),
    }
    .ok_or_else(changed)?;
    let p = plan(ctx, &row, &parse(input.clone())?)?;
    Ok(p.facts(&row))
}

// Verify that the source and the reviewed account still match after any network waits.
fn verify(c: &Conn, input: &Move, p: &Plan) -> Result<()> {
    let row = who::account(&c.ctx, &c.row.id).ok_or_else(changed)?;
    if plan(&c.ctx, &row, input)?.digest() != p.digest() {
        return Err(changed());
    }
    Ok(())
}

// A subset of an uncertain batch must not cause a second MOVE. Check after
// recording our own intent, so concurrent overlapping selections cannot slip by.
fn overlap(c: &Conn, key: &str, input: &Move) -> Result<()> {
    let pending: Option<String> = c.ctx.read(|db| {
        Ok(db
            .query_row(
                "SELECT r.id FROM receipts r WHERE r.workspace_id=? AND r.tool='mail.move' AND r.key<>?
             AND r.state IN ('sending','uncertain') AND EXISTS (
                 SELECT 1 FROM json_each(r.request,'$.message_ids') old
                 JOIN json_each(?) next ON old.value=next.value
             ) LIMIT 1",
                params![c.row.workspace_id, key, json!(input.message_ids).to_string()],
                |r| r.get(0),
            )
            .optional()?)
    })?;
    if let Some(id) = pending {
        return Err(Error::conflict("An earlier move of these emails still needs checking.")
            .recovery(
                "Check Inbox and the destination folder before settling the receipt. Do not repeat the move.",
            )
            .data(json!({"receipt_id":id})));
    }
    Ok(())
}

pub(super) async fn run(c: &Conn, k: Cfg, input: Move) -> Result<Value> {
    let p = plan(&c.ctx, &c.row, &input)?;
    if c.ctx.agreed()?.is_some_and(|f| f.content != Some(p.digest())) {
        return Err(changed());
    }
    // Reordering the selection or supplying a fresh tool key cannot repeat
    // an uncertain move. A different target cannot reuse a confirmed response.
    let uids = p.items.keys().map(u32::to_string).collect::<Vec<_>>().join(",");
    let key = format!("mail.move:{}:{}:{uids}", c.row.id, p.validity);
    let request = json!({"connection_id":c.row.id, "destination":p.destination,
        "message_ids":p.items.values().map(|i| &i.id).collect::<Vec<_>>(), "review":p.digest()});
    let summary = p.facts(&c.row).summary.unwrap_or_default();
    let mut partial = None;
    let result = c
        .ctx
        .external("mail.move", &key, &summary, request.clone(), || async {
            if let Err(e) = overlap(c, &key, &input) {
                return Dispatch::Rejected(e);
            }
            let m = match prepare(&k, &p).await.and_then(|m| {
                verify(c, &input, &p)?;
                Ok(m)
            }) {
                Ok(m) => m,
                Err(e) => return Dispatch::Rejected(e),
            };
            // Once MOVE starts, even a tagged NO can mean some messages moved.
            match execute(&k, m, &p, &uids).await {
                Ok(proof) => Dispatch::Confirmed(proof),
                Err(e) => {
                    let why = e.message.clone();
                    partial = Some(e);
                    Dispatch::Unknown(why)
                }
            }
        })
        .await;
    let receipt = result.map_err(|e| {
        if let Some(mut detail) = partial
            && e.code == Code::Uncertain
        {
            let mut data = detail.data.take().unwrap_or_else(|| json!({}));
            data["receipt_id"] = e.data.unwrap_or_default()["receipt_id"].clone();
            return detail.data(data);
        }
        e
    })?;
    if receipt.request != request {
        return Err(changed());
    }
    let mut out = receipt.response.ok_or_else(changed)?;
    out["receipt_id"] = json!(receipt.id);
    Ok(out)
}
