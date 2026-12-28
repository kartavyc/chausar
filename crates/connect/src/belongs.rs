//! A connection that belongs to a record, usually a client: a mailbox or a WhatsApp number that
//! is theirs. Such a connection is never picked by guessing, a new message from it has to be about
//! that client, and when the record goes it sends nothing until a person says whose it is.

use crate::connection::{self, Connection};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, NewEvent, Result, Subscriber};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The record a connection belongs to, as it was named when it was set.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Belongs {
    #[serde(rename = "type")]
    pub type_: String,
    pub id: String,
    pub title: String,
}

/// A record, by type and id.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordRef {
    #[serde(rename = "type")]
    pub type_: String,
    pub id: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BelongsInput {
    pub id: String,
    /// The record it belongs to, or null so it belongs to nobody.
    pub to: Option<RecordRef>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordBelongs {
    /// A record, such as an order, a project or a contact.
    pub record_id: String,
    /// The client.
    pub client_id: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Answer {
    /// Why a record that looks theirs is not, in plain words: it was moved by an agent or workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What a screen needs to let a person settle it, when `via` is `moved`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<MovedRecord>,
    pub belongs: bool,
    /// `self` when the record is the client, `relation` when it points at the client with one of
    /// its relation fields.
    pub via: Option<String>,
}

/// A record's client record, by id and title.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Named {
    pub id: String,
    pub title: String,
}

/// A record that an agent or workflow moved from one client to another.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MovedRecord {
    pub record_id: String,
    pub record_title: String,
    /// The relation field that was changed.
    pub field: String,
    pub from: Vec<Named>,
    pub to: Vec<Named>,
    /// `an agent`, `a workflow` or `the system`.
    pub by: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConfirmRecord {
    /// The record that was moved.
    pub record_id: String,
    /// The client it holds now, which the person says it belongs to.
    pub client_id: String,
}

/// A record whose move is waiting for a person, with the send that was refused because of it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WaitingRecord {
    #[serde(flatten)]
    pub moved: MovedRecord,
    /// The client whose account was refused.
    pub client_id: String,
    pub connection_id: String,
    /// Who tried to send: `an agent`, `a workflow` or `the system`.
    pub tried_by: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Confirmed {
    pub record_id: String,
    pub client_id: String,
    pub by: String,
    pub at: i64,
}

/// Only the owner, or a person with the right to administer, says whose a connection is.
pub fn require_person(ctx: &Ctx) -> Result<()> {
    if matches!(ctx.actor, Actor::Owner | Actor::Person { .. }) {
        return Ok(());
    }
    Err(Error::new(Code::Denied, "Only a person can say whose a connection is.")
        .recovery("Ask the owner to do it in Connections."))
}

fn objects_missing() -> Error {
    Error::unavailable("Records are not available here, so a connection cannot be tied to one.")
}

/// The record, if it exists and is live: its type and title.
async fn lookup(ctx: &Ctx, id: &str) -> Result<Option<(String, String)>> {
    if ctx.k.ops().get("objects.get").is_none() {
        return Err(objects_missing());
    }
    let sys = ctx.k.ctx(Actor::system("connect"), ctx.workspace().ok());
    match sys.call("objects.get", json!({ "id": id })).await {
        Ok(o) => {
            let gone = o.get("archived").and_then(Value::as_bool) == Some(true)
                || o.get("merged_into").is_some_and(|m| !m.is_null());
            Ok((!gone).then(|| {
                (
                    o["type"].as_str().unwrap_or_default().to_string(),
                    o["title"].as_str().unwrap_or_default().to_string(),
                )
            }))
        }
        Err(e) if e.code == Code::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Say whose a connection is, or clear it. The record must exist and be of the type named.
pub async fn set(ctx: &Ctx, id: &str, to: Option<&RecordRef>) -> Result<Connection> {
    require_person(ctx)?;
    let ws = ctx.workspace()?.to_string();
    let connector = ctx.read(|db| connection::get(db, &ws, id))?.connector;
    if connector == crate::adapters::linq::ID {
        return Err(crate::adapters::linq::setup());
    }
    if connector == crate::adapters::lark::ID {
        return Err(Error::invalid("This Feishu or Lark bot is linked to a personal account."));
    }
    let found = match to {
        Some(r) => {
            let (t, title) = lookup(ctx, &r.id).await?.ok_or_else(|| Error::not_found("record", &r.id))?;
            if t != r.type_ {
                return Err(Error::invalid(format!("That record is a {t}, not a {}.", r.type_)));
            }
            Some((r.id.clone(), t, title))
        }
        None => None,
    };
    ctx.write(|tx| {
        let (bid, bt, title) = match &found {
            Some((i, t, n)) => (Some(i.as_str()), Some(t.as_str()), Some(n.as_str())),
            None => (None, None, None),
        };
        tx.execute(
            "UPDATE connections SET belongs_id=?, belongs_type=?, belongs_title=?, orphaned=0, updated_at=? WHERE id=?",
            params![bid, bt, title, tx.now, id],
        )?;
        tx.emit(NewEvent::new(&ws, "connections", "belongs", id, json!({ "to": bid, "type": bt })))?;
        connection::get(tx, &ws, id)
    })
}

/// Does this record belong to that client: the client itself, or a record that holds exactly the
/// one client the engine remembers it holding (`objects.whose`), by its own fields or through what
/// it hangs on, any number of steps away. A bare link (`objects.link` with any name) does not count.
/// When what it holds now is not what is remembered (another client, a second one, none where there
/// was one, or one where the engine remembers none) it is "moved" and belongs to nobody for sending
/// until a person confirms that very move. A record that holds two clients at once belongs to
/// nobody for sending until a person says which one it is. This is the check other modules call
/// (`connections.record_belongs`).
pub async fn record_belongs(ctx: &Ctx, record_id: &str, client_id: &str) -> Result<Answer> {
    Ok(assess(ctx, record_id, client_id).await?.0)
}

/// What a confirmation would cover: the clients remembered, the clients held now, and their type.
struct Move {
    type_: String,
    from: Vec<String>,
    to: Vec<String>,
}

fn id_set(v: &Value) -> Vec<String> {
    let mut l = ids(v);
    l.sort();
    l.dedup();
    l
}

/// The answer, and the move a person would confirm.
async fn assess(ctx: &Ctx, record_id: &str, client_id: &str) -> Result<(Answer, Option<Move>)> {
    let no = Answer { belongs: false, via: None, note: None, moved: None };
    if record_id == client_id {
        return Ok((Answer { belongs: true, via: Some("self".into()), note: None, moved: None }, None));
    }
    if ctx.k.ops().get("objects.get").is_none() || ctx.k.ops().get("objects.whose").is_none() {
        return Ok((no, None));
    }
    let sys = ctx.k.ctx(Actor::system("connect"), ctx.workspace().ok());
    let client_type = match sys.call("objects.get", json!({ "id": client_id })).await {
        Ok(c) => c["type"].as_str().unwrap_or_default().to_string(),
        Err(e) if e.code == Code::NotFound => return Ok((no, None)),
        Err(e) => return Err(e),
    };
    let o = match sys.call("objects.get", json!({ "id": record_id })).await {
        Ok(o) => o,
        Err(e) if e.code == Code::NotFound => return Ok((no, None)),
        Err(e) => return Err(e),
    };
    let whose = sys.call("objects.whose", json!({ "id": record_id })).await?;
    let w = whose.as_array().into_iter().flatten().find(|w| w["type"] == client_type.as_str()).cloned();
    let Some(w) = w else { return Ok((no, None)) };
    let (remembered, now) = (id_set(&w["remembered"]), id_set(&w["now"]));
    // What a person would confirm: always from what the engine remembers to what it holds now, so a
    // confirmation never rests on an earlier one, and the newest replaces it.
    let mv = Move { type_: client_type.clone(), from: remembered.clone(), to: now.clone() };
    let conf = confirmation(ctx, record_id, &client_type)?
        .filter(|c| c.from == remembered && w["at"].as_i64().is_none_or(|m| c.at >= m));
    let settled = conf.as_ref().map_or_else(|| remembered.clone(), |c| c.to.clone());
    // The one a person said it is, when it holds more than one and they settled exactly that.
    let chosen = conf.as_ref().filter(|c| c.to == now && now.len() > 1).map(|c| c.client.clone());
    let fields: Vec<String> =
        w["fields"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect();
    let mine = |l: &[String]| l.iter().any(|i| i == client_id);
    let both = now.len() > 1;
    if now == settled && (!both || chosen.is_some()) {
        if mine(&now) && chosen.as_deref().is_none_or(|c| c == client_id) {
            return Ok((
                Answer { belongs: true, via: Some("relation".into()), note: None, moved: None },
                None,
            ));
        }
        return Ok((no, Some(mv)));
    }
    if !mine(&now) && !mine(&settled) {
        return Ok((no, Some(mv)));
    }
    // Everything else it hangs on, so a change made there is found as well.
    let through: Vec<String> = whose
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["type"] != client_type.as_str())
        .flat_map(|e| id_set(&e["now"]).into_iter().chain(id_set(&e["remembered"])))
        .collect();
    let by = mover(&sys, record_id, &settled, &now, &through).await;
    let (from, to) = (names(&sys, &settled).await, names(&sys, &now).await);
    let (f, t) = (join(&from), join(&to));
    let info = MovedRecord {
        record_id: record_id.to_string(),
        record_title: o["title"].as_str().unwrap_or_default().to_string(),
        field: fields.join(", "),
        from,
        to,
        by: who_plain(&by).to_string(),
    };
    let note = if now == settled {
        format!(
            "This record holds {t} at once, through what it hangs on. Nothing about it goes out from a client's account until a person says whose it is."
        )
    } else if both {
        format!(
            "This record was {f}'s and {} changed it, or what it hangs on, so it holds {t} at once. Nothing about it goes out from a client's account until a person says whose it is, or puts it back.",
            info.by
        )
    } else {
        format!(
            "This record was {f}'s and {} changed it, or what it hangs on, to {t}. Nothing about it goes out from a client's account until a person confirms it belongs to {t}, or puts it back.",
            info.by
        )
    };
    let m = mv;
    Ok((Answer { belongs: false, via: Some("moved".into()), note: Some(note), moved: Some(info) }, Some(m)))
}

/// Who changed what the record holds last: the newest change, in its own history or in the history
/// of what it hangs on, that touched one of these clients or one of the records between. Of changes
/// made in the same millisecond, one that names a client wins over one that names a record between,
/// then the record's own newest. A merge or a type's new field counts as whoever made it.
async fn mover(sys: &Ctx, record_id: &str, before: &[String], now: &[String], through: &[String]) -> String {
    let has = |v: &Value, l: &[String]| {
        let s = v.to_string();
        l.iter().any(|i| s.contains(&format!("\"{i}\"")))
    };
    let mut best: Option<(i64, u8, String)> = None;
    for id in std::iter::once(record_id).chain(through.iter().map(String::as_str)) {
        let h = sys.call("objects.history", json!({ "id": id })).await.unwrap_or(Value::Null);
        for c in h.as_array().into_iter().flatten() {
            if !matches!(c["kind"].as_str(), Some("updated" | "projected" | "created")) {
                continue;
            }
            let rank = if has(&c["changes"], before) || has(&c["changes"], now) {
                2
            } else if has(&c["changes"], through) {
                1
            } else {
                continue;
            };
            let actor = c["actor"].as_str().unwrap_or_default().to_string();
            let key = (c["at"].as_i64().unwrap_or_default(), rank, actor);
            if best.as_ref().is_none_or(|b| (key.0, key.1) > (b.0, b.1)) {
                best = Some(key);
            }
        }
    }
    best.map(|b| b.2).unwrap_or_default()
}

fn join(l: &[Named]) -> String {
    if l.is_empty() {
        "nobody".to_string()
    } else {
        l.iter().map(|n| n.title.as_str()).collect::<Vec<_>>().join(", ")
    }
}

/// A move a person confirmed: from, to, the client they said it belongs to, and when.
struct Confirmation {
    from: Vec<String>,
    to: Vec<String>,
    client: String,
    at: i64,
}

/// The move a person confirmed for this record, of clients of this type.
fn confirmation(ctx: &Ctx, record_id: &str, client_type: &str) -> Result<Option<Confirmation>> {
    let Ok(ws) = ctx.workspace().map(str::to_string) else { return Ok(None) };
    ctx.read(|db| {
        let r: Option<(Option<String>, Option<String>, String, i64)> = db
            .query_row(
                "SELECT from_owners, owners, client_id, at FROM record_confirmations WHERE workspace_id=? AND record_id=? AND owner_type=?",
                params![ws, record_id, client_type],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .ok();
        Ok(r.and_then(|(f, t, client, at)| {
            let parse = |s: Option<String>| s.and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| id_set(&v));
            Some(Confirmation { from: parse(f)?, to: parse(t)?, client, at })
        }))
    })
}

/// A person says a moved record belongs to the clients it holds now. Kept with who, when, and the
/// move it covers: from what the engine remembered to what it holds now. Any other move (to a third
/// client, a merge, a second relation) is not covered and needs a new yes. The newest confirmation
/// replaces the one before, so a record can be settled again after every move.
pub async fn confirm(ctx: &Ctx, record_id: &str, client_id: &str) -> Result<Confirmed> {
    require_person(ctx)?;
    let ws = ctx.workspace()?.to_string();
    let (a, m) = assess(ctx, record_id, client_id).await?;
    // It holds this client now and does not belong to it yet: moved, held by two, or settled for the
    // other of two by an earlier confirmation, which this one replaces.
    let holds = !a.belongs && m.as_ref().is_some_and(|m| m.to.iter().any(|i| i == client_id));
    let (true, Some(m)) = (holds, m) else {
        return Err(if a.belongs {
            Error::invalid("That record already belongs to this client, so there is nothing to confirm.")
        } else {
            Error::invalid("That record does not hold this client now, or nobody moved it, so there is nothing to confirm.")
                .recovery("Open the record and check its client.")
        });
    };
    let by = ctx.actor.to_string();
    ctx.write(|tx| {
        tx.execute(
            "INSERT INTO record_confirmations(workspace_id, record_id, client_id, version, by_actor, at, from_owners, owners, owner_type) VALUES (?,?,?,0,?,?,?,?,?)
             ON CONFLICT(workspace_id, record_id) DO UPDATE SET client_id=excluded.client_id, version=0, by_actor=excluded.by_actor, at=excluded.at,
               from_owners=excluded.from_owners, owners=excluded.owners, owner_type=excluded.owner_type",
            params![ws, record_id, client_id, by, tx.now, json!(m.from).to_string(), json!(m.to).to_string(), m.type_],
        )?;
        tx.execute("DELETE FROM moved_refusals WHERE workspace_id=? AND record_id=?", params![ws, record_id])?;
        tx.emit(NewEvent::new(
            &ws,
            "connections",
            "record_confirmed",
            record_id,
            json!({ "client_id": client_id, "by": by, "from": m.from, "to": m.to }),
        ))?;
        Ok(Confirmed { record_id: record_id.into(), client_id: client_id.into(), by: by.clone(), at: tx.now })
    })
}

fn ids(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

fn who_plain(actor: &str) -> &'static str {
    match actor.split(':').next().unwrap_or_default() {
        "agent" => "an agent",
        "workflow" => "a workflow",
        "owner" => "the owner",
        "person" => "a teammate",
        _ => "the system",
    }
}

/// A new message from a connection that is a client's must be about that client.
pub async fn check_about(ctx: &Ctx, c: &Connection, about: Option<&Value>) -> Result<()> {
    if c.orphaned {
        return Err(orphan_error(c));
    }
    let Some(b) = &c.belongs_to else { return Ok(()) };
    let id = about.and_then(|a| a.as_str().or_else(|| a.get("id").and_then(Value::as_str)));
    let whose = format!("{}'s", b.title);
    let Some(id) = id else {
        return Err(Error::invalid(format!(
            "This account is {whose}. A new message from it has to say which record it is about."
        ))
        .recovery("Add about: the client, or a record of theirs. Nothing was sent.")
        .data(json!({ "field": "about", "client_id": b.id })));
    };
    let a = record_belongs(ctx, id, &b.id).await?;
    if a.belongs {
        return Ok(());
    }
    if a.via.as_deref() == Some("moved") {
        remember(ctx, id, &b.id, &c.id);
        if a.moved.as_ref().is_some_and(|m| m.to.len() > 1) {
            return Err(Error::new(
                Code::Denied,
                format!("This account is {whose}, and that record holds more than one client at once, so nothing was sent from it until a person says whose it is."),
            )
            .recovery("The owner can say which client the record belongs to, or put it back.")
            .data(json!({ "moved": a.moved, "note": a.note, "connection_id": c.id })));
        }
        return Err(Error::new(
            Code::Denied,
            format!("This account is {whose}, and that record now holds another client than the one it had, which no person has confirmed, so nothing was sent from it."),
        )
        .recovery("The owner can say the record belongs to the client it holds now, or put it back.")
        .data(json!({ "moved": a.moved, "note": a.note, "connection_id": c.id })));
    }
    Err(Error::new(
        Code::Denied,
        format!("This account is {whose}, and that record is not theirs, so nothing was sent from it."),
    )
    .recovery("Send it from another account, or about a record of this client."))
}

/// Keep that a send was refused for a moved record, so it can be shown to the owner.
fn remember(ctx: &Ctx, record_id: &str, client_id: &str, connection_id: &str) {
    let Ok(ws) = ctx.workspace().map(str::to_string) else { return };
    let by = ctx.actor.to_string();
    let _ = ctx.write(|tx| {
        tx.execute(
            "INSERT INTO moved_refusals(workspace_id, record_id, client_id, connection_id, by_actor, at) VALUES (?,?,?,?,?,?)
             ON CONFLICT(workspace_id, record_id, client_id) DO UPDATE SET connection_id=excluded.connection_id, by_actor=excluded.by_actor, at=excluded.at",
            params![ws, record_id, client_id, connection_id, by, tx.now],
        )?;
        tx.emit(NewEvent::new(&ws, "connections", "moved_refused", record_id, json!({ "client_id": client_id })))?;
        Ok(())
    });
}

/// Records that are still waiting for a person after a send was refused for them. One a person
/// has settled since (confirmed, or put back) is dropped from the list.
pub async fn waiting(ctx: &Ctx) -> Result<Vec<WaitingRecord>> {
    let ws = ctx.workspace()?.to_string();
    let rows: Vec<(String, String, String, String, i64)> = ctx.read(|db| {
        let mut q = db.prepare(
            "SELECT record_id, client_id, connection_id, by_actor, at FROM moved_refusals WHERE workspace_id=? ORDER BY at DESC",
        )?;
        let r = q.query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
        Ok(r.collect::<std::result::Result<_, _>>()?)
    })?;
    let mut out = Vec::new();
    let mut settled = Vec::new();
    for (record_id, client_id, connection_id, by, at) in rows {
        match assess(ctx, &record_id, &client_id).await?.0.moved {
            Some(moved) => out.push(WaitingRecord {
                moved,
                client_id,
                connection_id,
                tried_by: who_plain(&by).to_string(),
                at,
            }),
            None => settled.push((record_id, client_id)),
        }
    }
    if !settled.is_empty() {
        ctx.write(|tx| {
            for (r, c) in &settled {
                tx.execute(
                    "DELETE FROM moved_refusals WHERE workspace_id=? AND record_id=? AND client_id=?",
                    params![ws, r, c],
                )?;
            }
            Ok(())
        })?;
    }
    Ok(out)
}

pub fn orphan_error(c: &Connection) -> Error {
    Error::new(
        Code::Denied,
        format!(
            "The record that {} belonged to is gone, so nothing is sent from it until a person says whose it is.",
            crate::who::account_name(c)
        ),
    )
    .recovery("The owner can say whose it is in Connections.")
    .data(json!({ "connection_id": c.id }))
}

/// A record that goes (archived or merged) leaves its connections with nobody.
pub struct Watch;
#[async_trait::async_trait]
impl Subscriber for Watch {
    async fn on_event(&self, k: &Kernel, e: &chausar_kernel::Event) -> Result<()> {
        if !matches!(e.kind.as_str(), "archived" | "merged") {
            return Ok(());
        }
        let Some(ws) = e.workspace_id.as_deref() else { return Ok(()) };
        k.db().write(|tx| orphan(tx, ws, &[e.entity_id.as_str()]))
    }
}

/// Connections that belonged to any of these records now belong to nobody and send nothing.
pub fn orphan(tx: &chausar_kernel::Tx, ws: &str, ids: &[&str]) -> Result<()> {
    for id in ids {
        let n = tx.execute(
            "UPDATE connections SET belongs_id=NULL, belongs_type=NULL, belongs_title=NULL, orphaned=1, updated_at=? WHERE belongs_id=? AND workspace_id=?",
            params![tx.now, id, ws],
        )?;
        if n > 0 {
            tx.emit(NewEvent::new(ws, "connections", "orphaned", id, json!({ "connections": n })))?;
        }
    }
    Ok(())
}

async fn names(sys: &Ctx, l: &[String]) -> Vec<Named> {
    let mut out = Vec::new();
    for id in l {
        let t = sys
            .call("objects.get", json!({ "id": id }))
            .await
            .ok()
            .and_then(|r| r["title"].as_str().map(str::to_string));
        out.push(Named { id: id.clone(), title: t.unwrap_or_else(|| "another record".into()) });
    }
    out
}
