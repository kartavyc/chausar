//! Only move mail filed from this account's INBOX. A UID is meaningful only
//! within that mailbox and UIDVALIDITY. Never emulate MOVE with EXPUNGE.
use super::*;
use crate::{connection::Connection, inbox, who};
use chausar_kernel::{
    Ctx, Dispatch, Facts,
    rusqlite::{OptionalExtension, params},
    shown::Shown,
};
use std::collections::{BTreeMap, BTreeSet};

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
            let mut m = match prepare(&k, &p).await.and_then(|m| {
                verify(c, &input, &p)?;
                Ok(m)
            }) {
                Ok(m) => m,
                Err(e) => return Dispatch::Rejected(e),
            };
            // Once MOVE starts, even a tagged NO can mean some messages moved.
            match execute(&mut m, &p, &uids).await {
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

fn code(rows: &Lines, name: &str) -> Option<u32> {
    let mut result = None;
    for (line, _) in rows {
        let upper = line.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix(&format!("* OK [{name} ")) {
            if result.is_some() {
                return None;
            }
            result = Some(number(rest.split_once(']')?.0)?);
        }
    }
    result
}

async fn matches(m: &mut Imap, uid: u32, item: &Item) -> bool {
    m.cmd(&format!("UID FETCH {uid} (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"))
        .await
        .is_ok_and(|rows| exact_header(&rows, uid, &item.rfc))
}

struct Prepared {
    imap: Imap,
    dest_validity: u32,
    next: Option<u32>,
}

async fn prepare(k: &Cfg, p: &Plan) -> Result<Prepared> {
    let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
    let caps = m.cmd("CAPABILITY").await?;
    if !caps.iter().any(|(line, _)| {
        line.to_ascii_uppercase()
            .strip_prefix("* CAPABILITY ")
            .is_some_and(|s| s.split_ascii_whitespace().any(|v| matches!(v, "MOVE" | "IMAP4REV2")))
    }) {
        return Err(Error::new(Code::NotAllowedNow, "This mail server cannot move emails safely."));
    }
    // A destination already holding a copy is not proof of this move.
    let dest = m.cmd(&format!("EXAMINE {}", quote(&p.destination))).await?;
    let dest_validity = code(&dest, "UIDVALIDITY").ok_or_else(changed)?;
    let next = code(&dest, "UIDNEXT");
    let (source, status) = m.command("SELECT INBOX").await?;
    if code(&source, "UIDVALIDITY") != Some(p.validity)
        || status.to_ascii_uppercase().starts_with("OK [READ-ONLY]")
    {
        return Err(changed());
    }
    for (&uid, item) in &p.items {
        if !matches(&mut m, uid, item).await {
            return Err(changed());
        }
    }
    Ok(Prepared { imap: m, dest_validity, next })
}

fn sequence(set: &str) -> Option<Vec<u32>> {
    let mut ids = vec![];
    for part in set.split(',') {
        let (first, last) = part.split_once(':').unwrap_or((part, part));
        let (a, b) = (number(first)?, number(last)?);
        if b < a || b - a >= LIMIT as u32 || ids.len() + (b - a) as usize >= LIMIT {
            return None;
        }
        ids.extend(a..=b);
    }
    (ids.iter().collect::<BTreeSet<_>>().len() == ids.len()).then_some(ids)
}

// Accept only an actual response code, with an exact one-to-one UID map.
fn mapping(rows: Lines, status: String, dest: u32, p: &Plan) -> Option<BTreeMap<u32, u32>> {
    let mut result = None;
    for (line, literal) in rows.into_iter().chain([(format!("* {status}"), None)]) {
        if literal.is_some() {
            return None;
        }
        let upper = line.to_ascii_uppercase();
        let Some(rest) = upper.strip_prefix("* OK [COPYUID") else { continue };
        if result.is_some() {
            return None;
        }
        let mut parts = rest.strip_prefix(' ')?.split_once(']')?.0.split_ascii_whitespace();
        if number(parts.next()?)? != dest {
            return None;
        }
        let from = sequence(parts.next()?)?;
        let to = sequence(parts.next()?)?;
        if parts.next().is_some() || from.len() != to.len() || from.iter().any(|id| !p.items.contains_key(id))
        {
            return None;
        }
        result = Some(from.into_iter().zip(to).collect());
    }
    Some(result.unwrap_or_default())
}

// Only an explicit empty SEARCH proves absence. A vanished source alone
// cannot distinguish a move from another client's deletion.
async fn locate(m: &mut Prepared, p: &Plan, item: &Item) -> Option<u32> {
    let rows = m.imap.cmd(&format!("EXAMINE {}", quote(&p.destination))).await.ok()?;
    if code(&rows, "UIDVALIDITY") != Some(m.dest_validity) {
        return None;
    }
    let rows = m.imap.cmd(&format!("UID SEARCH HEADER Message-ID {}", quote(&item.rfc))).await.ok()?;
    let id = one_uid(rows)?;
    if id < m.next? || !matches(&mut m.imap, id, item).await {
        return None;
    }
    Some(id)
}

async fn execute(m: &mut Prepared, p: &Plan, uids: &str) -> Result<Value> {
    let mut moved = BTreeMap::new();
    let mut still = Vec::new();
    if let Ok((rows, status)) = m.imap.command(&format!("UID MOVE {uids} {}", quote(&p.destination))).await
        && let Some(map) = mapping(rows, status, m.dest_validity, p)
        && m.next.is_none_or(|next| map.values().all(|&dest| dest >= next))
    {
        moved = map;
        let mut absent = vec![];
        for (&uid, item) in &p.items {
            if moved.contains_key(&uid) {
                continue;
            }
            if let Ok(rows) = m.imap.cmd(&format!("UID SEARCH UID {uid}")).await {
                match rows.as_slice() {
                    [(s, None)] if s.eq_ignore_ascii_case("* SEARCH") => absent.push((uid, item)),
                    [(s, None)] if s.eq_ignore_ascii_case(&format!("* SEARCH {uid}")) => still.push(&item.id),
                    _ => {}
                }
            }
        }
        for (uid, item) in absent {
            if let Some(dest) = locate(m, p, item).await
                && !moved.values().any(|&other| other == dest)
            {
                moved.insert(uid, dest);
            }
        }
    }
    let confirmed = moved
        .iter()
        .map(|(uid, dest)| {
            json!({
                "message_id":p.items[uid].id, "external_id":format!("{}:{dest}",m.dest_validity)
            })
        })
        .collect::<Vec<_>>();
    if moved.len() != p.items.len() {
        let unresolved = p
            .items
            .iter()
            .filter(|(uid, _)| !moved.contains_key(uid))
            .map(|(_, item)| &item.id)
            .collect::<Vec<_>>();
        return Err(Error::new(Code::Uncertain, format!("The mail server confirmed {} of {} moves.", moved.len(), p.items.len()))
            .recovery("Check Inbox and the destination folder before settling the receipt. Do not repeat the move.")
            .data(json!({"confirmed":confirmed,"unconfirmed":unresolved,"still_in_inbox":still,"destination":p.destination})));
    }
    Ok(json!({"moved":confirmed,"destination":p.destination}))
}
