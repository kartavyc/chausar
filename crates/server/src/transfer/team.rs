//! A workspace file can describe who did the work. It cannot name a grant here.
//! The existing transfer receipt holds the review across restarts, including after wake.
//! Only an explicit choice by the receiving owner can attach an open task to a local grant.

mod archive;
mod chat;
pub use chat::{HistoricalAuthor, chat_authors};

use crate::devices::{self, task_people};
pub(super) use archive::{Author, collect, portable_sender, validate};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup, Tx, base, hold};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Default)]
struct Receipt {
    authors: Vec<Author>,
    decisions: BTreeMap<String, Decision>,
}

#[derive(Serialize, Deserialize)]
struct Decision {
    request: String,
    target: Option<String>,
    assigned: usize,
}

#[derive(Serialize, JsonSchema)]
struct TransferCandidate {
    key: String,
    name: String,
    joined: i64,
    // Display only, matching the owner's paired devices list. Linked devices share one choice.
    device_suffixes: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct TransferAuthor {
    key: String,
    name: String,
    messages: u64,
    tasks: Vec<String>,
    unavailable: usize,
    assigned: usize,
    deferred: bool,
    matched: Option<String>,
    ended: bool,
}

#[derive(Serialize, JsonSchema)]
struct TransferTeam {
    seen: String,
    agents: u64,
    files: u64,
    tasks: u64,
    messages: u64,
    paused_routines: Vec<String>,
    held: bool,
    authors: Vec<TransferAuthor>,
    candidates: Vec<TransferCandidate>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MatchTransferAuthor {
    seen: String,
    author: String,
    choice: TransferChoice,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum TransferChoice {
    Defer,
    Match { key: String },
}

fn changed() -> Error {
    Error::conflict("The team or the work changed. Review the move again.")
}

pub(super) fn record(tx: &Tx, id: &str, ws: &str, authors: &[Author]) -> Result<()> {
    if authors.is_empty() {
        return Ok(());
    }
    let mut task = tx.prepare("SELECT 1 FROM tasks WHERE workspace_id=? AND id=?")?;
    for author in authors {
        for key in &author.tasks {
            if !task.exists(params![ws, key])? {
                return Err(changed());
            }
        }
    }
    // Keep local choices out of the archive, the public counts and the event stream.
    let receipt = Receipt { authors: authors.to_vec(), ..Default::default() };
    tx.execute(
        "UPDATE transfers SET counts=json_set(counts,'$._team',json(?))
         WHERE direction='in' AND bundle_id=? AND workspace_id=?",
        params![serde_json::to_string(&receipt)?, id, ws],
    )?;
    Ok(())
}

fn latest(db: &Connection, ws: &str) -> Result<Option<(String, serde_json::Value)>> {
    Ok(db
        .query_row(
            "SELECT bundle_id, counts FROM transfers WHERE workspace_id=? AND direction='in'
         ORDER BY rowid DESC LIMIT 1",
            [ws],
            |r| Ok((r.get(0)?, chausar_kernel::json_col(r, "counts")?)),
        )
        .optional()?)
}

struct Review {
    bundle: String,
    receipt: Receipt,
    view: TransferTeam,
    available: BTreeMap<String, Vec<String>>,
}

type MemberDevices = (chausar_kernel::kernel::TaskPerson, Vec<(String, i64, i64)>);

// Ask the same resolver as tasks.people which continuous grant a device represents.
// Linked phones and laptops count once. Equal display names do not establish a link.
fn roster(k: &chausar_kernel::Kernel, db: &Connection, ws: &str) -> Result<Vec<MemberDevices>> {
    let mut members: BTreeMap<_, MemberDevices> = task_people::list(db, ws, &Actor::Owner)?
        .into_iter()
        .filter(|p| !p.owner)
        .map(|p| (p.key.clone(), (p, vec![])))
        .collect();
    let mut q = db.prepare(
        "SELECT id,created_at,handoff_revision FROM devices WHERE role='member'
         AND revoked_at IS NULL AND platform IS NOT ?2 AND (workspaces IS NULL OR workspaces='*'
         OR EXISTS(SELECT 1 FROM json_each(CASE WHEN json_valid(workspaces) THEN workspaces ELSE '[]' END)
                   WHERE value=?1)) ORDER BY id",
    )?;
    let mut rows = q.query(params![ws, devices::chrome::PLATFORM])?;
    while let Some(row) = rows.next()? {
        let device_id: String = row.get(0)?;
        let actor = Actor::Person { device_id: device_id.clone(), role: chausar_kernel::Role::Member };
        let reader = k.ctx(actor, Some(ws));
        let key = match devices::workspace_reader(&reader, db, ws) {
            Ok(Some(key)) => key,
            Ok(None) => continue,
            Err(e) if e.code == chausar_kernel::Code::NotFound => continue,
            Err(e) => return Err(e),
        };
        if let Some((_, linked)) = members.get_mut(&key) {
            linked.push((device_id, row.get(1)?, row.get(2)?));
        }
    }
    Ok(members.into_values().filter(|(_, linked)| !linked.is_empty()).collect())
}

// Bind both transfer reviews to continuous owner authority and the actual
// readers of this workspace. Detect an agent limit even if it was later undone.
pub(super) fn scope(c: &Ctx, db: &Connection) -> Result<String> {
    let ws = c.workspace()?;
    let access = devices::team_access(db, ws, &c.actor, c.k.now())?;
    let ids: Vec<_> = access.readers.iter().map(|p| &p.device_id).collect();
    let epoch: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE topic='devices' AND kind='updated'
         AND (entity_id IN (SELECT value FROM json_each(?)) OR entity_id=?)",
        params![serde_json::to_string(&ids)?, c.authenticated_device()],
        |r| r.get(0),
    )?;
    let grant = if let Some(id) = c.authenticated_device() {
        let resolve = c.k.ext::<chausar_kernel::kernel::OwnerDevices>().ok_or_else(changed)?;
        Some(resolve.0(db, id)?.ok_or_else(changed)?.grant)
    } else {
        None
    };
    Ok(devices::hash(&serde_json::to_string(&(access.revision, epoch, grant))?))
}

fn review(c: &Ctx, db: &Connection) -> Result<Option<Review>> {
    super::instance::owner(c, db)?;
    let ws = c.workspace()?;
    let space = base::workspace(db, ws)?;
    if space.state != base::WorkspaceState::Active || space.kind != base::WorkspaceKind::Business {
        return Ok(None);
    }
    let Some((bundle, mut counts)) = latest(db, ws)? else { return Ok(None) };
    let Some(team) = counts.get_mut("_team") else { return Ok(None) };
    let receipt: Receipt = serde_json::from_value(team.take())?;
    let hold = hold::get(db, ws)?;

    let mut candidates = vec![];
    let mut revisions = vec![];
    for (p, devices) in roster(&c.k, db, ws)? {
        let joined = devices.iter().map(|d| d.1).min().ok_or_else(changed)?;
        let device_suffixes = devices
            .iter()
            .filter(|(id, _, _)| id.len() > 8)
            .filter_map(|(id, _, _)| id.get(id.len() - 8..).map(str::to_owned))
            .collect();
        revisions.extend(devices);
        candidates.push(TransferCandidate { key: p.key, name: p.name, joined, device_suffixes });
    }
    let mut authors = vec![];
    let mut available = BTreeMap::new();
    let mut task_scope = vec![];
    let mut tasks = db.prepare(
        "SELECT t.title,t.updated_at,t.state,t.agent_id,t.run_id,t.attempts
         FROM tasks t WHERE t.workspace_id=? AND t.id=? AND t.state NOT IN ('done','cancelled')
         AND NOT EXISTS(SELECT 1 FROM task_people WHERE task_id=t.id)
         AND NOT EXISTS(SELECT 1 FROM task_set_aside WHERE id=t.id AND state<>'on_board')",
    )?;
    let messages = db
        .prepare(
            "SELECT device_id,count(*) FROM messages WHERE workspace_id=? AND sender='person'
         AND device_id IS NOT NULL GROUP BY device_id",
        )?
        .query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    for a in &receipt.authors {
        let saved = receipt.decisions.get(&a.key);
        let target = saved.and_then(|s| s.target.as_ref());
        let matched = target.filter(|k| candidates.iter().any(|p| p.key == **k)).cloned();
        let mut titles = vec![];
        let mut ids = vec![];
        if target.is_none() {
            for id in &a.tasks {
                if let Some((title, scope)) = tasks
                    .query_row(params![ws, id], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            (
                                r.get::<_, i64>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, Option<String>>(3)?,
                                r.get::<_, Option<String>>(4)?,
                                r.get::<_, i64>(5)?,
                            ),
                        ))
                    })
                    .optional()?
                {
                    titles.push(title);
                    ids.push(id.clone());
                    task_scope.push((id, scope));
                }
            }
        }
        authors.push(TransferAuthor {
            key: a.key.clone(),
            name: a.name.clone(),
            messages: messages.get(&a.key).copied().unwrap_or_default(),
            unavailable: if target.is_none() { a.tasks.len() - ids.len() } else { 0 },
            assigned: saved.map_or(0, |d| d.assigned),
            tasks: titles,
            deferred: saved.is_some() && target.is_none(),
            ended: target.is_some() && matched.is_none(),
            matched,
        });
        available.insert(a.key.clone(), ids);
    }
    let paused_routines = if counts["routines"].as_u64().unwrap_or_default() > 0 {
        db.prepare("SELECT title FROM routines WHERE workspace_id=? AND state='paused' ORDER BY title,id")?
            .query_map([ws], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    } else {
        vec![]
    };
    let n = |table: &str| counts[table].as_u64().unwrap_or_default();
    let mut view = TransferTeam {
        seen: String::new(),
        agents: n("agents"),
        tasks: n("tasks"),
        messages: n("messages"),
        files: n("files"),
        paused_routines,
        held: hold.is_some(),
        authors,
        candidates,
    };
    view.seen = devices::hash(&serde_json::to_string(&(
        ws,
        space.name,
        space.updated_at,
        c.authenticated_device(),
        &bundle,
        &receipt,
        &view,
        scope(c, db)?,
        revisions,
        task_scope,
        hold,
    ))?);
    Ok(Some(Review { bundle, receipt, view, available }))
}

fn apply(c: &Ctx, tx: &Tx, input: MatchTransferAuthor) -> Result<TransferTeam> {
    let ws = c.workspace()?;
    let mut r = review(c, tx)?.ok_or_else(changed)?;
    let request = devices::hash(&serde_json::to_string(&(ws, c.authenticated_device(), &input))?);
    let saved = r.receipt.decisions.get(&input.author);
    if saved.is_some_and(|d| d.request == request) {
        return Ok(r.view);
    }
    if r.view.held || input.seen != r.view.seen || saved.is_some_and(|d| d.target.is_some()) {
        return Err(changed());
    }
    let ids = r.available.get(&input.author).ok_or_else(changed)?;
    let target = match input.choice {
        TransferChoice::Defer => None,
        TransferChoice::Match { key } => {
            // An old message author can have the same name as the current assignee.
            // Only a real assignment reserves a teammate, including on older receipts.
            if ids.is_empty()
                || !r.view.candidates.iter().any(|p| p.key == key)
                || r.receipt.decisions.values().any(|d| d.assigned > 0 && d.target.as_ref() == Some(&key))
            {
                return Err(changed());
            }
            // Only untouched, open tasks from this receipt. A cleared assignment has a
            // revision too, so it cannot be resurrected. Never start or recreate a task.
            let owner = devices::workspace_reader(c, tx, ws)?.ok_or_else(changed)?;
            for id in ids {
                tx.execute(
                    "INSERT INTO task_people(task_id,person_key,from_key,revision,assigned_at)
                     VALUES(?,?,?,?,?)",
                    params![id, key, owner, uuid::Uuid::now_v7().simple().to_string(), tx.now],
                )?;
                tx.execute(
                    "UPDATE tasks SET updated_at=? WHERE id=? AND workspace_id=?",
                    params![tx.now, id, ws],
                )?;
                tx.emit(NewEvent::new(ws, "tasks", "assigned_person", id, json!({})))?;
            }
            Some(key)
        }
    };
    let assigned = if target.is_some() { ids.len() } else { 0 };
    r.receipt.decisions.insert(input.author, Decision { request, target, assigned });
    tx.execute(
        "UPDATE transfers SET counts=json_set(counts,'$._team',json(?))
         WHERE direction='in' AND bundle_id=? AND workspace_id=?",
        params![serde_json::to_string(&r.receipt)?, r.bundle, ws],
    )?;
    Ok(review(c, tx)?.ok_or_else(changed)?.view)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("transfer.review_team", "Review teammates after a workspace move").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                Ok(review(&c, &snapshot)?.map(|r| r.view))
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.match_author", "Match a teammate’s transferred work")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: MatchTransferAuthor| async move { c.write(|tx| apply(&c, tx, i)) },
    );
}
