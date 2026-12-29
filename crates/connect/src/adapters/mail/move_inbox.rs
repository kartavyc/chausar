//! Only move mail filed from this account's INBOX. A UID is meaningful only
//! within that mailbox and UIDVALIDITY. Never emulate MOVE with EXPUNGE.
use super::organize::{self, Item, number};
use super::*;
use crate::{connection::Connection, tools::connector_result, who};
use chausar_kernel::{
    Ctx, Dispatch, Facts,
    rusqlite::{Connection as Db, OptionalExtension, params},
    shown::Shown,
};
use std::collections::BTreeMap;

mod check;
pub(super) use check::capabilities;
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
struct Plan {
    mailbox: String,
    destination: String,
    validity: u32,
    items: BTreeMap<u32, Item>,
}

fn changed() -> Error {
    Error::conflict("The account or the messages in Inbox changed. Check them before moving anything.")
}

fn plan(ctx: &Ctx, row: &Connection, input: &Move) -> Result<Plan> {
    let ws = ctx.workspace()?;
    ctx.read(|db| plan_from(db, ws, row, input))
}

fn plan_from(db: &Db, ws: &str, row: &Connection, input: &Move) -> Result<Plan> {
    let dest = &input.destination;
    if !folders::valid_id(dest) || dest.eq_ignore_ascii_case("INBOX") {
        return Err(Error::invalid("Choose an existing mail folder other than Inbox."));
    }
    if !(1..=LIMIT).contains(&input.message_ids.len()) {
        return Err(Error::invalid("Choose between 1 and 25 received emails to move."));
    }
    let mut p =
        Plan { mailbox: email::binding(row), destination: dest.clone(), validity: 0, items: BTreeMap::new() };
    for id in &input.message_ids {
        let source = organize::source(db, ws, row, id)?;
        if source.folder.is_some() {
            return Err(changed());
        }
        if (p.validity != 0 && p.validity != source.validity)
            || p.items.insert(source.uid, source.item).is_some()
        {
            return Err(changed());
        }
        p.validity = source.validity;
    }
    Ok(p)
}

pub(super) fn proves_original(db: &Db, row: &Connection, request: &Value) -> Result<bool> {
    let input: Move = parse(request.clone())?;
    let p = plan_from(db, &row.workspace_id, row, &input)?;
    Ok(request["review"].as_str() == Some(p.digest().as_str()))
}

impl Plan {
    fn digest(&self) -> String {
        crate::content_hash(&json!(self))
    }

    fn facts(&self, row: &Connection) -> Facts {
        let account = who::account_name(row);
        let folder = &self.destination;
        let mut shown = vec![Shown::new("Account", &account), Shown::new("Destination folder", folder)];
        shown.extend(self.items.values().map(|item| item.shown("Email in Inbox")));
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
    let row = organize::account(ctx, input)?;
    let p = plan(ctx, &row, &parse(input.clone())?)?;
    Ok(p.facts(&row))
}

// Verify that the source and the reviewed account still match after any network waits.
fn verify(c: &Conn, input: &Move, p: &Plan) -> Result<()> {
    let row = organize::current_account(c)?;
    if plan(&c.ctx, &row, input)?.digest() != p.digest() {
        return Err(changed());
    }
    Ok(())
}

// A subset of an uncertain batch must not cause a second MOVE. Check after
// recording our own intent, so concurrent overlapping selections cannot slip by.
fn overlap(c: &Conn, key: &str, input: &Move) -> Result<()> {
    let pending: Option<String> = c.ctx.read(|db| {
        super::folder_management::check_folder_change(db, c, &input.destination)?;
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
    run_checked(c, k, input, None).await
}

pub(super) async fn file(c: &Conn, pending: &filing::Pending) -> Result<Value> {
    let k = cfg(c)?;
    let destination = pending.verify(c, None)?;
    let input = Move { message_ids: vec![pending.message_id.clone()], destination };
    run_checked(c, k, input, Some(pending)).await
}

async fn run_checked(c: &Conn, k: Cfg, input: Move, pending: Option<&filing::Pending>) -> Result<Value> {
    let p = plan(&c.ctx, &c.row, &input)?;
    if c.ctx.agreed()?.is_some_and(|f| f.content != Some(p.digest())) {
        return Err(changed());
    }
    // Reordering the selection or supplying a fresh tool key cannot repeat
    // an uncertain move. A different target cannot reuse a confirmed response.
    let uids = p.items.keys().map(u32::to_string).collect::<Vec<_>>().join(",");
    let key = format!("mail.move:{}:{}:{uids}", c.row.id, p.validity);
    let mut request = json!({"connection_id":c.row.id, "destination":p.destination,
        "message_ids":p.items.values().map(|i| &i.id).collect::<Vec<_>>(), "review":p.digest()});
    if let Some(pending) = pending {
        request["filing_rule_id"] = json!(pending.rule_id);
    }
    let summary = p.facts(&c.row).summary.unwrap_or_default();
    let mut partial = None;
    let result = c
        .ctx
        .external_with_approval_result(
            "mail.move",
            &key,
            &summary,
            request.clone(),
            Some(connector_result),
            || async {
                if let Err(e) = overlap(c, &key, &input) {
                    return Dispatch::Rejected(e);
                }
                let m = match prepare(&k, &p, pending.map(|_| c)).await.and_then(|m| {
                    verify(c, &input, &p)?;
                    overlap(c, &key, &input)?;
                    if let Some(pending) = pending {
                        pending.verify(c, Some(m.dest_validity))?;
                    }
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
            },
        )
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
    let response = receipt.response.as_ref().ok_or_else(changed)?;
    Ok(connector_result(&receipt.id, response))
}
