//! Giving a workspace's work to another of the owner's engines, and taking it back.
//!
//! The unit is the workspace: its agents, workflows and routines go on there while this computer is
//! off. One agent alone cannot work elsewhere, because the records it reads and writes are here;
//! that would need the two engines to keep one workspace in step, which Chausar does not do.
//!
//! Giving is a move (`moving.rs`). Taking back is pulled by this engine, because a server can seldom
//! reach a desktop computer: there it is put asleep and packed (`transfer.release`), the file comes
//! here and is checked, it is switched on here as the owner chose, and only then is the copy there
//! archived (`transfer.released`). Each step is written down first. Before it is switched on here,
//! a failure wakes it there again; it is never awake in both.

use crate::moving::{self, MoveWorkspace, die_after, gone_here, wake_here};
use crate::servers::{Server, load, remote_call, unreachable};
use crate::transfer::{self, unpack::Arrived};
use chausar_kernel::hold::{self, Keep, WakeList, Why};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Kernel, Op, Result, Secret, db::enum_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

chausar_kernel::machine! {
    /// A workspace whose work is given to another of the owner's engines.
    WorkerMachine: "worker" on "workers";
    states WorkerState {
        Giving = "giving" ("Moving to the other engine."),
        Working = "working" ("Its agents and workflows work there, also while this computer is off."),
        Releasing = "releasing" ("Being taken back: asleep there and packed."),
        Fetching = "fetching" ("Its file is coming here."),
        Checked = "checked" ("Here, asleep, and the same as what left there."),
        WakingHere = "waking_here" ("Being switched on here, as the owner chose."),
        Back = "back" final ("Works here again; the copy there is archived."),
        NotGiven = "not_given" final ("It could not be moved, and works here as before.")
    }
    events WorkerEvent {
        Gave = "gave", Failed = "failed", TakeBack = "take_back", Packed = "packed", Fetched = "fetched",
        SwitchOn = "switch_on", Woke = "woke", Stayed = "stayed", NotWoken = "not_woken"
    }
    Giving: Gave => Working, Failed => NotGiven;
    Working: TakeBack => Releasing;
    Releasing: Packed => Fetching, Stayed => Working;
    Fetching: Fetched => Checked, Stayed => Working;
    Checked: SwitchOn => WakingHere, Stayed => Working;
    WakingHere: Woke => Back, NotWoken => Checked;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Worker {
    pub id: String,
    pub workspace_id: String,
    /// The workspace's name as it was here.
    pub workspace_name: String,
    pub server_id: String,
    pub state: WorkerState,
    /// What went wrong the last time, in plain words.
    pub problem: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}
fn worker(r: &rusqlite::Row) -> rusqlite::Result<Worker> {
    Ok(Worker {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        workspace_name: r.get("workspace_name")?,
        server_id: r.get("server_id")?,
        state: enum_col(r, "state")?,
        problem: r.get("problem")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
const SELECT: &str = "SELECT w.*, coalesce(s.name, '') AS workspace_name FROM workers w LEFT JOIN workspaces s ON s.id=w.workspace_id";
fn get(k: &Kernel, id: &str) -> Result<Worker> {
    k.db().read(|c| {
        c.query_row(&format!("{SELECT} WHERE w.id=?"), [id], worker)
            .optional()?
            .ok_or_else(|| Error::not_found("worker", id))
    })
}
fn advance(k: &Kernel, id: &str, e: WorkerEvent, problem: Option<&str>) -> Result<()> {
    let to = k.db().write(|tx| {
        let to = tx.advance::<WorkerMachine>(id, e, problem)?;
        tx.execute("UPDATE workers SET problem=? WHERE id=?", params![problem, id])?;
        Ok(to)
    })?;
    die_after("CHAUSAR_WORKER_DIE_AFTER", to.as_str());
    Ok(())
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct GiveInput {
    pub server_id: String,
    pub workspace_id: String,
    /// `content` of the list of what would start (`transfer.waking` here) that the owner saw.
    pub seen: String,
    #[serde(default)]
    pub keep: Keep,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct TakeBackInput {
    pub worker_id: String,
    /// `content` of the list of what would start there (`servers.take_back_list`) that the owner saw.
    pub seen: String,
    #[serde(default)]
    pub keep: Keep,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct WorkerInput {
    pub worker_id: String,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ReleaseInput {
    pub workspace_id: String,
    /// A ticket from the engine taking it back (`transfer.expect` there).
    pub ticket: String,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Released {
    /// Where the file is fetched from, once: `/transfer/out/<token>`.
    pub url: String,
    pub size: u64,
    pub rows: BTreeMap<String, u64>,
    pub bytes: u64,
    pub pieces: u64,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ReleasedInput {
    pub workspace_id: String,
    /// It works on the other engine now: archive it here. Otherwise wake it here again.
    pub gone: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ThereNow {
    /// Current authority of the saved login on the other server.
    pub role: Option<chausar_kernel::Role>,
    pub server: Option<Server>,
    /// Every workspace on that engine, with its work.
    pub workspaces: Vec<WorkThere>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct WorkThere {
    pub id: String,
    pub name: String,
    /// Given from this computer.
    pub from_here: bool,
    pub agents: u64,
    pub workflows: u64,
    /// What its agents are doing now, by title.
    pub running: Vec<String>,
}

fn owner(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only the owner can give work to another engine or take it back.")),
    }
}

/// Give a workspace's work to another engine: move it there.
async fn give(c: &Ctx, i: GiveInput) -> Result<Worker> {
    if crate::servers::remote_role(c, &i.server_id).await? != chausar_kernel::Role::Owner {
        return Err(Error::new(Code::Denied, "Only an owner on that server can receive a workspace.")
            .recovery("Check the login on the other server before giving it work."));
    }
    let _busy = moving::Busy::take(&i.workspace_id).ok_or_else(moving::already_moving)?;
    let id = c.write(|tx| {
        let busy: Option<String> = tx
            .query_row(
                "SELECT id FROM workers WHERE workspace_id=? AND state NOT IN ('back','not_given')",
                [&i.workspace_id],
                |r| r.get(0),
            )
            .optional()?;
        if busy.is_some() {
            return Err(Error::new(Code::Conflict, "This workspace already works on another engine."));
        }
        let id = new_id("wkr");
        tx.execute(
            "INSERT INTO workers(id,workspace_id,server_id,state,created_at,updated_at) VALUES(?,?,?,'giving',?,?)",
            params![id, i.workspace_id, i.server_id, tx.now, tx.now],
        )?;
        Ok(id)
    })?;
    let mut move_id = None;
    let r = moving::move_held(
        c,
        &MoveWorkspace {
            server_id: i.server_id,
            workspace_id: i.workspace_id.clone(),
            seen: i.seen,
            keep: i.keep,
        },
        &mut move_id,
    )
    .await;
    c.write(|tx| Ok(tx.execute("UPDATE workers SET move_id=? WHERE id=?", params![move_id, id])?))?;
    match r {
        Ok(_) => advance(&c.k, &id, WorkerEvent::Gave, None)?,
        Err(e) => {
            // Awake here again: it was not given. Otherwise it is asleep in both until the other
            // engine answers, and settling decides.
            if !c.k.is_held(&i.workspace_id) {
                advance(&c.k, &id, WorkerEvent::Failed, Some(&e.message))?;
            } else {
                c.write(|tx| {
                    Ok(tx.execute("UPDATE workers SET problem=? WHERE id=?", params![e.message, id])?)
                })?;
                drop(_busy);
                moving::settle_later(&c.k);
            }
            return Err(e);
        }
    }
    get(&c.k, &id)
}

/// The other engine's address and token, for fetching the file.
fn reach(c: &Ctx, id: &str) -> Result<(String, String)> {
    let s: Server = c.read(|db| {
        db.query_row("SELECT * FROM servers WHERE id=?", [id], load)
            .optional()?
            .ok_or_else(|| Error::not_found("server", id))
    })?;
    chausar_net::secret::may_carry_text(&s.url)?;
    let token = c.k.vault().get(&format!("server:{id}:token"))?.ok_or_else(|| {
        Error::new(Code::AuthRequired, format!("Chausar has no way to sign in to {}.", s.name))
            .recovery("Remove it and add it again with a new code.")
    })?;
    Ok((s.url, token.expose().to_string()))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Counts {
    rows: BTreeMap<String, u64>,
    bytes: u64,
    pieces: u64,
    size: u64,
}

/// Fetch the file, going on from what arrived when the connection breaks.
async fn fetch(c: &Ctx, w: &Worker, url: &str, size: u64, file_id: &str) -> Result<()> {
    let (base, token) = reach(c, &w.server_id)?;
    let path = transfer::path_of(&c.k, file_id)?;
    let http =
        reqwest::Client::builder().connect_timeout(Duration::from_secs(20)).build().unwrap_or_default();
    for attempt in 0..20u64 {
        let have = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if have >= size {
            return Ok(());
        }
        let r = http
            .get(format!("{base}{url}"))
            .bearer_auth(&token)
            .header(reqwest::header::RANGE, format!("bytes={have}-"))
            .send()
            .await;
        let r = match r {
            Ok(r) if r.status().is_success() => r,
            Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
                return Err(Error::new(Code::NotFound, "The file there is no longer there to fetch.")
                    .recovery("Take it back again; it is packed anew."));
            }
            Ok(r) => {
                tracing::warn!(status = %r.status(), "taking back: the other engine refused the file");
                tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
                continue;
            }
            Err(e) => {
                tracing::warn!(error = %e, "taking back: no answer");
                tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
                continue;
            }
        };
        // A server that ignores where to start sends it all again.
        let append = r.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(append)
            .write(true)
            .truncate(!append)
            .open(&path)?;
        let mut stream = r.bytes_stream();
        use futures::StreamExt;
        let mut broke = false;
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(b) => std::io::Write::write_all(&mut f, &b)?,
                Err(e) => {
                    tracing::warn!(error = %e, "taking back: the connection broke; going on from what arrived");
                    broke = true;
                    break;
                }
            }
        }
        std::io::Write::flush(&mut f)?;
        if broke {
            tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
        }
    }
    Err(Error::unavailable("The file could not be fetched from the other engine.")
        .recovery("Check the connection, then take it back again."))
}

/// Ask the other engine, waiting as long as packing takes.
async fn ask(c: &Ctx, server: &str, op: &str, input: Value) -> Result<Value> {
    let (base, token) = reach(c, server)?;
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(6 * 3600))
        .build()
        .unwrap_or_default();
    let r = http.post(format!("{base}/api/op/{op}")).bearer_auth(token).json(&input).send().await;
    let v: Value = match r {
        Ok(r) => r.json().await.map_err(|e| unreachable(&base, e))?,
        Err(e) => {
            crate::servers::heard(&c.k, server, crate::servers::Heard::NoAnswer(crate::servers::why_not(&e)));
            return Err(unreachable(&base, e));
        }
    };
    crate::servers::heard(&c.k, server, crate::servers::Heard::Answered);
    if let Some(ok) = v.get("ok") {
        return Ok(ok.clone());
    }
    Err(v
        .get("error")
        .cloned()
        .and_then(|e| serde_json::from_value(e).ok())
        .unwrap_or_else(|| Error::internal(v.to_string())))
}

async fn take_back(c: &Ctx, i: &TakeBackInput) -> Result<Worker> {
    let k = &c.k;
    let w = get(k, &i.worker_id)?;
    let _busy = moving::Busy::take(&w.workspace_id).ok_or_else(moving::already_moving)?;
    if w.state == WorkerState::Working {
        c.write(|tx| {
            tx.execute(
                "UPDATE workers SET seen=?, keep=?, file_id=NULL, counts=NULL WHERE id=?",
                params![i.seen, serde_json::to_string(&i.keep)?, w.id],
            )?;
            Ok(())
        })?;
        advance(k, &w.id, WorkerEvent::TakeBack, None)?;
    } else if !matches!(
        w.state,
        WorkerState::Releasing | WorkerState::Fetching | WorkerState::Checked | WorkerState::WakingHere
    ) {
        return Err(Error::new(Code::NotAllowedNow, "This work is not on another engine now."));
    }
    let r = take_back_steps(c, &w.id).await;
    if let Err(e) = &r {
        let now = get(k, &w.id)?;
        let settled = if now.state == WorkerState::WakingHere {
            // Awake here; the copy there is archived once it answers.
            Err(e.clone())
        } else {
            // Not switched on here: it works there again.
            stay_there(c, &now, &e.message).await
        };
        if let Err(e) = settled {
            // The other engine went quiet in the middle. Asked again and again until it answers.
            drop(_busy);
            moving::settle_later(k);
            return Err(e);
        }
    }
    r?;
    get(k, &w.id)
}

async fn take_back_steps(c: &Ctx, id: &str) -> Result<()> {
    let k = &c.k;
    let mut w = get(k, id)?;
    let vault = k.vault().clone();
    if w.state == WorkerState::Releasing {
        let ticket = c.write(|tx| transfer::new_ticket(tx, &w.workspace_id))?;
        let r: Released = serde_json::from_value(
            ask(
                c,
                &w.server_id,
                "transfer.release",
                json!({ "workspace_id": w.workspace_id, "ticket": ticket }),
            )
            .await?,
        )?;
        let counts = Counts { rows: r.rows, bytes: r.bytes, pieces: r.pieces, size: r.size };
        let file_id = transfer::incoming(k, r.size)?;
        // The download link is a capability: it is kept in the vault, not in the table.
        c.write(|tx| {
            vault.put(tx, &format!("worker:{id}:file"), &Secret::new(r.url.clone()))?;
            tx.execute(
                "UPDATE workers SET file_id=?, counts=? WHERE id=?",
                params![file_id, serde_json::to_string(&counts)?, id],
            )?;
            Ok(())
        })?;
        advance(k, id, WorkerEvent::Packed, None)?;
        w = get(k, id)?;
    }
    let (file_id, counts): (Option<String>, Option<String>) = c.read(|db| {
        Ok(db.query_row("SELECT file_id, counts FROM workers WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?)
    })?;
    let counts: Counts = counts.as_deref().map(serde_json::from_str).transpose()?.unwrap_or_default();
    if w.state == WorkerState::Fetching {
        let file_id = file_id.clone().ok_or_else(|| Error::internal("no file to fetch"))?;
        let url = vault
            .get(&format!("worker:{id}:file"))?
            .ok_or_else(|| Error::internal("no address to fetch from"))?;
        fetch(c, &w, url.expose(), counts.size, &file_id).await?;
        transfer::arrived_whole(k, &file_id)?;
        let (k2, actor, f2) = (k.clone(), c.actor.to_string(), file_id.clone());
        let a: Arrived = tokio::task::spawn_blocking(move || transfer::import_file(&k2, &actor, &f2))
            .await
            .map_err(|e| Error::internal(e.to_string()))??;
        if a.added != counts.rows || a.bytes != counts.bytes || a.pieces != counts.pieces {
            return Err(Error::conflict(
                "What arrived here is not the same as what left there, so it stays there.",
            )
            .recovery("Take it back again."));
        }
        if let Ok(p) = transfer::path_of(k, &file_id) {
            std::fs::remove_file(p).ok();
        }
        c.write(|tx| vault.remove_prefix(tx, &format!("worker:{id}:")))?;
        advance(k, id, WorkerEvent::Fetched, None)?;
        w = get(k, id)?;
    }
    if w.state == WorkerState::Checked {
        let (seen, keep): (String, String) = c.read(|db| {
            Ok(db.query_row("SELECT seen, keep FROM workers WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })?;
        let keep: Keep = serde_json::from_str(&keep)?;
        let list: WakeList = c.read(|db| k.waking(db, &w.workspace_id))?;
        if list.content != seen {
            return Err(Error::conflict(
                "What would start here differs from what you saw there, so it stays there.",
            )
            .recovery("Look at its list again and take it back again.")
            .data(serde_json::to_value(&list)?));
        }
        advance(k, id, WorkerEvent::SwitchOn, None)?;
        if let Err(e) = k.wake(&c.actor.to_string(), &w.workspace_id, &seen, &keep) {
            advance(k, id, WorkerEvent::NotWoken, Some(&e.message))?;
            return Err(e);
        }
        restore(k, &w.workspace_id)?;
        w = get(k, id)?;
    }
    if w.state == WorkerState::WakingHere {
        // Awake here: the copy there may go. Until it has answered, it stays asleep there.
        ask(c, &w.server_id, "transfer.released", json!({ "workspace_id": w.workspace_id, "gone": true }))
            .await?;
        advance(k, id, WorkerEvent::Woke, None)?;
    }
    Ok(())
}
/// It left as an archived workspace here; back, it is in use again.
fn restore(k: &Kernel, ws: &str) -> Result<()> {
    k.db().write(|tx| {
        let state: String = tx.query_row("SELECT state FROM workspaces WHERE id=?", [ws], |r| r.get(0))?;
        if state == "archived" {
            tx.advance::<chausar_kernel::base::WorkspaceMachine>(
                ws,
                chausar_kernel::base::WorkspaceEvent::Restore,
                Some("taken back"),
            )?;
        }
        Ok(())
    })
}

/// Taking back stopped before it was switched on here: it works there again. Whatever came here is
/// put away first, so it is never awake in both.
async fn stay_there(c: &Ctx, w: &Worker, why: &str) -> Result<()> {
    let k = &c.k;
    if w.state == WorkerState::WakingHere {
        return Ok(());
    }
    if k.db().read(|db| hold::get(db, &w.workspace_id))?.is_some_and(|h| h.why == Why::Arrived) {
        gone_here(k, &w.workspace_id)?;
    }
    if !k.is_held(&w.workspace_id) {
        // Awake here: that is the place it works now.
        return Ok(());
    }
    match ask(c, &w.server_id, "transfer.released", json!({ "workspace_id": w.workspace_id, "gone": false }))
        .await
    {
        Ok(_) => {
            let file_id: Option<String> = k.db().read(|db| {
                Ok(db.query_row("SELECT file_id FROM workers WHERE id=?", [&w.id], |r| r.get(0))?)
            })?;
            if let Some(f) = file_id
                && let Ok(p) = transfer::path_of(k, &f)
            {
                std::fs::remove_file(p).ok();
            }
            k.db().write(|tx| k.vault().remove_prefix(tx, &format!("worker:{}:", w.id)))?;
            advance(k, &w.id, WorkerEvent::Stayed, Some(why))
        }
        Err(e) => {
            Err(Error::unavailable("The other engine stopped answering while the work was being taken back.")
                .recovery(
                    "It is asleep there until that engine answers; then it works there again by itself.",
                )
                .detail(e.message))
        }
    }
}

/// Settle what a stopped engine left half done. Returns how many still wait for the other engine.
pub(crate) async fn settle_once(k: &Kernel) -> usize {
    let open: Vec<Worker> = k
        .db()
        .read(|c| {
            let mut q =
                c.prepare(&format!("{SELECT} WHERE w.state NOT IN ('back','not_given','working')"))?;
            Ok(q.query_map([], worker)?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap_or_default();
    let c = k.ctx(Actor::Owner, None);
    let mut waiting = 0;
    for w in open {
        // Being given or taken back right now: that call settles it. Held while settling, so two
        // settling loops never act on one workspace together.
        let Some(_busy) = moving::Busy::take(&w.workspace_id) else {
            waiting += 1;
            continue;
        };
        let r = match w.state {
            WorkerState::Giving => {
                let state: Option<String> = k
                    .db()
                    .read(|db| {
                        Ok(db
                            .query_row(
                                "SELECT m.state FROM moves m JOIN workers w ON w.move_id=m.id WHERE w.id=?",
                                [&w.id],
                                |r| r.get(0),
                            )
                            .optional()?)
                    })
                    .unwrap_or(None);
                match state.as_deref() {
                    Some("archived") => advance(k, &w.id, WorkerEvent::Gave, None),
                    _ if !k.is_held(&w.workspace_id) => {
                        advance(k, &w.id, WorkerEvent::Failed, Some("It stopped before it was moved."))
                    }
                    _ => {
                        waiting += 1;
                        Ok(())
                    }
                }
            }
            WorkerState::WakingHere if k.is_held(&w.workspace_id) => {
                match advance(k, &w.id, WorkerEvent::NotWoken, Some("stopped while switching on here")) {
                    Ok(()) => {
                        stay_there(&c, &get(k, &w.id).unwrap_or(w.clone()), "stopped while switching on here")
                            .await
                    }
                    Err(e) => Err(e),
                }
            }
            WorkerState::WakingHere => {
                match ask(
                    &c,
                    &w.server_id,
                    "transfer.released",
                    json!({ "workspace_id": w.workspace_id, "gone": true }),
                )
                .await
                {
                    Ok(_) => advance(k, &w.id, WorkerEvent::Woke, None),
                    Err(e) => Err(e),
                }
            }
            _ => stay_there(&c, &w, "this computer stopped while taking it back").await,
        };
        if let Err(e) = r {
            waiting += 1;
            tracing::warn!(error = ?e, worker = %w.id, "work given to another engine is waiting for it to answer");
        }
    }
    waiting
}

/// What the other engine is doing now.
async fn there_now(c: &Ctx, id: &str) -> Result<ThereNow> {
    let role = crate::servers::remote_role(c, id).await?;
    let all = remote_call(c, id, "workspaces.list", json!({}), None).await?;
    let ours: Vec<String> = c.read(|db| {
        let mut q = db.prepare("SELECT workspace_id FROM workers WHERE server_id=? AND state='working'")?;
        Ok(q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    let mut out = vec![];
    for w in all.as_array().cloned().unwrap_or_default() {
        let ws = w["id"].as_str().unwrap_or_default().to_string();
        if w["state"].as_str() == Some("archived") {
            continue;
        }
        let count = |v: Option<Value>| v.and_then(|v| v.as_array().map(|a| a.len() as u64)).unwrap_or(0);
        let agents = count(remote_call(c, id, "agents.list", json!({}), Some(&ws)).await.ok());
        let workflows = count(remote_call(c, id, "workflows.list", json!({}), Some(&ws)).await.ok());
        let running = remote_call(c, id, "runs.list", json!({ "open": true, "limit": 20 }), Some(&ws))
            .await
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|r| r["title"].as_str().map(str::to_string))
            .collect();
        out.push(WorkThere {
            from_here: ours.contains(&ws),
            name: w["name"].as_str().unwrap_or_default().to_string(),
            id: ws,
            agents,
            workflows,
            running,
        });
    }
    let server =
        c.read(|db| Ok(db.query_row("SELECT * FROM servers WHERE id=?", [id], load).optional()?))?;
    Ok(ThereNow { server, role: Some(role), workspaces: out })
}

pub fn register(o: &mut chausar_kernel::op::Registry) {
    o.add(
        Op::new(Effect::Admin, "servers.give", "Give a workspace's work to another engine")
            .describe("Move a workspace to another of your engines, so its agents, workflows and routines work there, also while this computer is off. Take it back the same way.")
            .ui_only()
            .timeout(6 * 3600),
        |c: Ctx, i: GiveInput| async move {
            owner(&c)?;
            give(&c, i).await
        },
    );
    o.add(
        Op::read("servers.workers", "Work given to other engines")
            .describe("Workspaces whose work is given to another engine, and where taking them back stands.")
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            owner(&c)?;
            c.read(|db| {
                let mut q = db.prepare(&format!(
                    "{SELECT} WHERE w.state <> 'not_given' ORDER BY w.created_at DESC LIMIT 200"
                ))?;
                Ok(q.query_map([], worker)?.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    o.add(
        Op::read("servers.work", "What runs on another engine")
            .describe(
                "Every workspace on another engine, with its agents, workflows and what they are doing now.",
            )
            .ui_only(),
        |c: Ctx, i: chausar_kernel::ById| async move {
            owner(&c)?;
            there_now(&c, &i.id).await
        },
    );
    o.add(
        Op::read("servers.take_back_list", "What would start when work comes back")
            .describe(
                "Before taking work back: everything that would start here, as the other engine lists it.",
            )
            .ui_only(),
        |c: Ctx, i: WorkerInput| async move {
            owner(&c)?;
            let w = get(&c.k, &i.worker_id)?;
            let v = remote_call(
                &c,
                &w.server_id,
                "transfer.waking",
                json!({ "workspace_id": w.workspace_id }),
                None,
            )
            .await?;
            Ok::<WakeList, Error>(serde_json::from_value(v)?)
        },
    );
    o.add(
        Op::new(Effect::Admin, "servers.take_back", "Take work back from another engine")
            .describe("Bring a workspace back from another engine: asleep there, checked here, switched on here as you chose, then archived there. Never awake in both.")
            .ui_only()
            .timeout(6 * 3600),
        |c: Ctx, i: TakeBackInput| async move {
            owner(&c)?;
            take_back(&c, &i).await
        },
    );
    o.add(
        Op::new(Effect::Admin, "transfer.release", "Let another engine take a workspace back")
            .describe("Put a workspace to sleep here and pack it for the owner's other engine, which takes it back with the ticket it gave.")
            .ui_only()
            .timeout(6 * 3600),
        |c: Ctx, i: ReleaseInput| async move {
            owner(&c)?;
            release(&c, &i).await
        },
    );
    o.add(
        Op::new(Effect::Admin, "transfer.released", "Finish letting a workspace go")
            .describe("After another engine took a workspace back: archive it here if it works there now, or wake it here again.")
            .ui_only(),
        |c: Ctx, i: ReleasedInput| async move {
            owner(&c)?;
            let held = c.read(|db| hold::get(db, &i.workspace_id))?;
            match (i.gone, held.map(|h| h.why)) {
                (true, Some(Why::Leaving)) => gone_here(&c.k, &i.workspace_id)?,
                (true, Some(Why::Left)) => {}
                (false, Some(Why::Leaving)) => wake_here(&c.k, &i.workspace_id)?,
                (false, None) => {}
                _ => {
                    return Err(Error::new(Code::NotAllowedNow, "That workspace is not being taken back from here."));
                }
            }
            Ok(json!({ "done": true }))
        },
    );
}

/// On the engine the work is taken back from: asleep, drained, packed for the ticket.
async fn release(c: &Ctx, i: &ReleaseInput) -> Result<Released> {
    let k = &c.k;
    match c.read(|db| hold::get(db, &i.workspace_id))?.map(|h| h.why) {
        None => k.db().write(|tx| hold::put(tx, &i.workspace_id, Why::Leaving))?,
        Some(Why::Leaving) => {}
        Some(_) => {
            return Err(Error::new(
                Code::NotAllowedNow,
                "This workspace does not work here, so it cannot be taken back from here.",
            ));
        }
    }
    let r = async {
        let mut waited = 0;
        loop {
            let running: i64 = k.db().read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs WHERE workspace_id=? AND state='running'",
                    [&i.workspace_id],
                    |r| r.get(0),
                )?)
            })?;
            if running == 0 {
                break;
            }
            waited += 1;
            if waited > 1200 {
                return Err(Error::new(
                    Code::Timeout,
                    "Work in this workspace is still running there, so it was not taken back.",
                )
                .recovery("Wait for it to finish, or stop it there, then take it back again."));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let (id, p) = transfer::export_file(k, &i.workspace_id, Some(i.ticket.clone())).await?;
        let token = k.db().write(|tx| transfer::out_token(tx, &id))?;
        Ok(Released {
            url: format!("/transfer/out/{token}"),
            size: p.size,
            rows: p.rows,
            bytes: p.bytes,
            pieces: p.files,
        })
    }
    .await;
    if r.is_err() {
        wake_here(k, &i.workspace_id)?;
    }
    r
}
