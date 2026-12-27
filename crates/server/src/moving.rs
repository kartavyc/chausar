//! Moving a workspace between the owner's own engines, never awake in both.
//!
//! Steps, each written down before the next so a broken move goes on from where it was:
//!
//! 1. `asleep_here`: held here (`hold::Why::Leaving`); 2. `drained`: work running here has ended;
//! 3. `packed`: a file made with a one-time ticket from the other engine (`transfer.expect`), so it
//!    takes the work under way and the records of what was sent; 4. `sent`: uploaded, resuming a
//!    broken connection from what arrived; 5. `checked`: brought in there (asleep) and its rows,
//!    bytes and pieces compared with what left; 6. `waking`: switched on there as the owner chose,
//!    with the list the owner saw (`seen`); 7. `archived`: held here as gone (`Why::Left`) and
//!    archived. Moving back replaces this archived copy, in one transaction, only once the new
//!    file has been checked.
//!
//! A failure before `waking` wakes it here again, so it is awake in exactly one place. At
//! `waking` the other engine is asked which it is; while it cannot be reached it stays asleep in
//! both, never awake in both, and the next attempt (or the next start) settles it.

use crate::servers::{client, load, remote_call, unreachable};
use crate::transfer::{self, unpack::Arrived};
use chausar_kernel::hold::{self, Keep, WakeList, Why};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Kernel, Op, Result, base, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct MoveWorkspace {
    /// Where to move it.
    pub server_id: String,
    pub workspace_id: String,
    /// `content` of the list of what would start (`transfer.waking` here) that the owner saw.
    pub seen: String,
    /// What to keep as it was there; everything else takes its default.
    #[serde(default)]
    pub keep: Keep,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Moved {
    pub move_id: String,
    /// The last step done: asleep_here, drained, packed, sent, checked, waking, woken, archived.
    pub state: String,
    /// Rows, bytes and pieces that left, and what the other engine brought in.
    pub rows: BTreeMap<String, u64>,
    pub bytes: u64,
    pub pieces: u64,
    pub there: Option<Arrived>,
    /// It works there now, and is archived here.
    pub archived_here: bool,
    /// What stays here, in plain words.
    pub stays: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Counts {
    rows: BTreeMap<String, u64>,
    bytes: u64,
    pieces: u64,
}

chausar_kernel::machine! {
    /// A workspace on its way to another of the owner's engines. Each step is written down before
    /// the next begins, so a broken move goes on from where it stopped.
    MoveMachine: "move" on "moves";
    states MoveState {
        Started = "started" ("Asked for; nothing changed yet."),
        AsleepHere = "asleep_here" ("Asleep here: nothing new starts in it."),
        Drained = "drained" ("Work that was running here has ended."),
        Packed = "packed" ("Its file is made, for the other engine only."),
        Sent = "sent" ("The other engine has the whole file."),
        Checked = "checked" ("Brought in there, asleep, and the same as what left."),
        Waking = "waking" ("Being switched on there, as the owner chose."),
        Woken = "woken" ("Awake there."),
        Archived = "archived" final ("Works there; the copy here is archived.")
    }
    events MoveEvent {
        Sleep = "sleep", Drain = "drain", Pack = "pack", Send = "send", Check = "check",
        SwitchOn = "switch_on", Woke = "woke", Archive = "archive",
        Restart = "restart", Repack = "repack", NotWoken = "not_woken"
    }
    Started: Sleep => AsleepHere;
    AsleepHere: Drain => Drained, Restart => Started;
    Drained: Pack => Packed, Restart => Started;
    Packed: Send => Sent, Restart => Started;
    Sent: Check => Checked, Repack => Drained, Restart => Started;
    Checked: SwitchOn => Waking, Restart => Started;
    Waking: Woke => Woken, NotWoken => Checked, Archive => Archived;
    Woken: Archive => Archived;
}
/// The event that brings a move from one step to another, or none if that is not a step it takes.
fn event(from: &str, to: &str) -> Option<MoveEvent> {
    Some(match (from, to) {
        (_, "started") => MoveEvent::Restart,
        (_, "asleep_here") => MoveEvent::Sleep,
        ("sent", "drained") => MoveEvent::Repack,
        (_, "drained") => MoveEvent::Drain,
        (_, "packed") => MoveEvent::Pack,
        (_, "sent") => MoveEvent::Send,
        ("waking", "checked") => MoveEvent::NotWoken,
        (_, "checked") => MoveEvent::Check,
        (_, "waking") => MoveEvent::SwitchOn,
        (_, "woken") => MoveEvent::Woke,
        (_, "archived") => MoveEvent::Archive,
        _ => return None,
    })
}

const STEPS: &[&str] =
    &["started", "asleep_here", "drained", "packed", "sent", "checked", "waking", "woken", "archived"];
fn step(s: &str) -> usize {
    STEPS.iter().position(|x| *x == s).unwrap_or(0)
}

struct Move {
    id: String,
    ws: String,
    server: String,
    state: String,
    file_id: Option<String>,
    upload_id: Option<String>,
    keep: Keep,
    seen: String,
    counts: Counts,
}
fn save(k: &Kernel, m: &Move, error: Option<&str>) -> Result<()> {
    k.db().write(|tx| {
        let was: String = tx.query_row("SELECT state FROM moves WHERE id=?", [&m.id], |r| r.get(0))?;
        if was != m.state {
            let e = event(&was, &m.state)
                .ok_or_else(|| Error::internal(format!("a move cannot go from {was} to {}", m.state)))?;
            tx.advance::<MoveMachine>(&m.id, e, error)?;
        }
        tx.execute(
            "UPDATE moves SET file_id=?, upload_id=?, counts=?, error=?, updated_at=? WHERE id=?",
            params![m.file_id, m.upload_id, serde_json::to_string(&m.counts)?, error, tx.now, m.id],
        )?;
        Ok(())
    })?;
    die_after("CHAUSAR_MOVE_DIE_AFTER", &m.state);
    Ok(())
}
/// Workspaces a move or a taking back is working on in this engine now; settling leaves them alone.
static BUSY: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
pub(crate) struct Busy(String);
impl Busy {
    /// `None` when something else is already moving it.
    pub(crate) fn take(ws: &str) -> Option<Busy> {
        let mut b = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        b.insert(ws.to_string()).then(|| Busy(ws.to_string()))
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}
pub(crate) fn is_busy(ws: &str) -> bool {
    BUSY.lock().unwrap_or_else(|e| e.into_inner()).contains(ws)
}
pub(crate) fn already_moving() -> Error {
    Error::new(Code::Conflict, "This workspace is already being moved.").recovery("Wait for that to finish.")
}

/// A test can stop the engine dead right after any step, as a crash would.
pub(crate) fn die_after(var: &str, state: &str) {
    if std::env::var(var).is_ok_and(|s| s == state) {
        std::process::abort();
    }
}
fn open(k: &Kernel, i: &MoveWorkspace) -> Result<Move> {
    k.db().write(|tx| {
        let row = tx
            .query_row(
                "SELECT id, state, file_id, upload_id, counts FROM moves WHERE workspace_id=? AND server_id=? AND state NOT IN ('archived') ORDER BY created_at DESC LIMIT 1",
                params![i.workspace_id, i.server_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?, r.get::<_, Option<String>>(4)?)),
            )
            .optional()?;
        let keep = serde_json::to_string(&i.keep)?;
        // Awake here again since that attempt (it stopped before the other engine took over): what
        // was packed may be old, so it starts again from the beginning.
        let awake_here = hold::get(tx, &i.workspace_id)?.is_none_or(|h| h.why != Why::Leaving);
        let row = match row {
            Some((id, state, ..)) if awake_here && step(&state) > step("started") && step(&state) < step("waking") => {
                tx.advance::<MoveMachine>(&id, MoveEvent::Restart, Some("awake here again since"))?;
                Some((id, "started".to_string(), None, None, None))
            }
            row => row,
        };
        Ok(match row {
            Some((id, state, file_id, upload_id, counts)) => {
                tx.execute("UPDATE moves SET keep=?, seen=? WHERE id=?", params![keep, i.seen, id])?;
                Move {
                    id,
                    ws: i.workspace_id.clone(),
                    server: i.server_id.clone(),
                    state,
                    file_id,
                    upload_id,
                    keep: i.keep.clone(),
                    seen: i.seen.clone(),
                    counts: counts.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default(),
                }
            }
            None => {
                let id = new_id("mov");
                tx.execute(
                    "INSERT INTO moves(id,workspace_id,server_id,state,keep,seen,created_at,updated_at) VALUES(?,?,?,'started',?,?,?,?)",
                    params![id, i.workspace_id, i.server_id, keep, i.seen, tx.now, tx.now],
                )?;
                Move {
                    id,
                    ws: i.workspace_id.clone(),
                    server: i.server_id.clone(),
                    state: "started".into(),
                    file_id: None,
                    upload_id: None,
                    keep: i.keep.clone(),
                    seen: i.seen.clone(),
                    counts: Counts::default(),
                }
            }
        })
    })
}

/// The other engine's address and token.
fn reach(c: &Ctx, id: &str) -> Result<(String, String)> {
    let s: crate::servers::Server = c.read(|db| {
        db.query_row("SELECT * FROM servers WHERE id=?", [id], load)
            .optional()?
            .ok_or_else(|| Error::not_found("server", id))
    })?;
    // A whole workspace goes this way, not only the token.
    chausar_net::secret::may_carry_text(&s.url)?;
    let token = c.k.vault().get(&format!("server:{id}:token"))?.ok_or_else(|| {
        Error::new(Code::AuthRequired, format!("Chausar has no way to sign in to {}.", s.name))
            .recovery("Remove it and add it again with a new code.")
    })?;
    Ok((s.url, token.expose().to_string()))
}
fn answer(v: Value) -> Result<Value> {
    if let Some(ok) = v.get("ok") {
        return Ok(ok.clone());
    }
    Err(v
        .get("error")
        .cloned()
        .and_then(|e| serde_json::from_value(e).ok())
        .unwrap_or_else(|| Error::internal(v.to_string())))
}
/// Upload the file, going on from what arrived when the connection breaks.
async fn send(c: &Ctx, m: &mut Move) -> Result<()> {
    let (url, token) = reach(c, &m.server)?;
    let path = transfer::path_of(&c.k, m.file_id.as_deref().unwrap_or_default())?;
    let size = std::fs::metadata(&path)?.len();
    let http = client_long();
    for attempt in 0..20u32 {
        let id = match &m.upload_id {
            Some(id) => id.clone(),
            None => {
                let r = http
                    .post(format!("{url}/transfer/in"))
                    .bearer_auth(&token)
                    .header("x-chausar-size", size)
                    .body(Vec::<u8>::new())
                    .send()
                    .await
                    .map_err(|e| unreachable(&url, e))?;
                let v = answer(r.json().await.map_err(|e| unreachable(&url, e))?)?;
                let id = v["id"].as_str().unwrap_or_default().to_string();
                m.upload_id = Some(id.clone());
                save(&c.k, m, None)?;
                id
            }
        };
        let have = async {
            let r = http
                .get(format!("{url}/transfer/in/{id}"))
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| unreachable(&url, e))?;
            answer(r.json().await.map_err(|e| unreachable(&url, e))?)
        }
        .await;
        let have = match have {
            Ok(v) => v["received"].as_u64().unwrap_or(0),
            Err(e) if attempt < 19 => {
                tracing::warn!(error = ?e, "move: asking how much arrived");
                tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
                continue;
            }
            Err(e) => return Err(e),
        };
        if have >= size {
            return Ok(());
        }
        let mut f = tokio::fs::File::open(&path).await?;
        tokio::io::AsyncSeekExt::seek(&mut f, std::io::SeekFrom::Start(have)).await?;
        let body = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::with_capacity(f, 1 << 20));
        let r = http
            .put(format!("{url}/transfer/in/{id}?offset={have}"))
            .bearer_auth(&token)
            .body(body)
            .send()
            .await;
        match r {
            Ok(r) => {
                if let Ok(v) = r.json::<Value>().await
                    && answer(v.clone()).is_ok_and(|v| v["received"].as_u64() == Some(size))
                {
                    return Ok(());
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, have, "move: the connection broke; going on from what arrived")
            }
        }
        tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
    }
    Err(Error::unavailable("The file could not be sent to the other engine.")
        .recovery("Check the connection, then move it again; it goes on from where it stopped."))
}
fn client_long() -> reqwest::Client {
    let _ = client;
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .redirect(chausar_net::secret::redirects())
        .build()
        .unwrap_or_default()
}

/// Is it awake there? `None` when the other engine cannot be asked.
async fn awake_there(c: &Ctx, m: &Move) -> Option<bool> {
    match remote_call(c, &m.server, "transfer.waking", json!({ "workspace_id": m.ws }), None).await {
        Ok(v) => Some(v.get("hold").is_none_or(Value::is_null)),
        Err(e) if e.code == Code::NotFound => Some(false),
        Err(_) => None,
    }
}
pub(crate) fn wake_here(k: &Kernel, ws: &str) -> Result<()> {
    k.db().write(|tx| {
        if hold::get(tx, ws)?.is_some_and(|h| h.why == Why::Leaving) {
            hold::lift(tx, ws)?;
        }
        Ok(())
    })
}
pub(crate) fn gone_here(k: &Kernel, ws: &str) -> Result<()> {
    k.db().write(|tx| {
        hold::put(tx, ws, Why::Left)?;
        let state: String = tx.query_row("SELECT state FROM workspaces WHERE id=?", [ws], |r| r.get(0))?;
        if state != "archived" {
            tx.advance::<base::WorkspaceMachine>(ws, base::WorkspaceEvent::Archive, None)?;
        }
        Ok(())
    })
}

async fn steps(c: &Ctx, m: &mut Move) -> Result<Option<Arrived>> {
    let k = &c.k;
    if step(&m.state) < step("asleep_here") {
        k.db().write(|tx| hold::put(tx, &m.ws, Why::Leaving))?;
        m.state = "asleep_here".into();
        save(k, m, None)?;
    }
    if step(&m.state) < step("drained") {
        // Work running here ends by itself; nothing new starts while it is asleep.
        let mut waited = 0;
        loop {
            let running: i64 = k.db().read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs WHERE workspace_id=? AND state='running'",
                    [&m.ws],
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
                    "Work in this workspace is still running, so it was not moved.",
                )
                .recovery("Wait for it to finish, or stop it, then move it again."));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        m.state = "drained".into();
        save(k, m, None)?;
    }
    if step(&m.state) < step("packed") {
        let t = remote_call(c, &m.server, "transfer.expect", json!({ "workspace_id": m.ws }), None).await?;
        let ticket = t["ticket"].as_str().map(str::to_string);
        let (id, p) = transfer::export_file(k, &m.ws, ticket).await?;
        m.file_id = Some(id);
        m.upload_id = None;
        m.counts = Counts { rows: p.rows, bytes: p.bytes, pieces: p.files };
        m.state = "packed".into();
        save(k, m, None)?;
    }
    if step(&m.state) < step("sent") {
        send(c, m).await?;
        m.state = "sent".into();
        save(k, m, None)?;
    }
    let mut there = None;
    if step(&m.state) < step("checked") {
        let up = m.upload_id.clone().unwrap_or_default();
        let r = remote_call(c, &m.server, "transfer.import", json!({ "file_id": up }), None).await;
        let v = match r {
            Ok(v) => v,
            Err(e) => {
                // A ticket is good for one file: begin again from a new one next time.
                m.state = "drained".into();
                save(k, m, Some(&e.message))?;
                return Err(e);
            }
        };
        let a: Arrived = serde_json::from_value(v)?;
        if a.added != m.counts.rows || a.bytes != m.counts.bytes || a.pieces != m.counts.pieces {
            m.state = "drained".into();
            save(k, m, Some("counts differ"))?;
            return Err(Error::conflict("The other engine did not receive the same records and files, so the move stopped.")
                .recovery("Move it again. Its copy there is asleep and is replaced next time.")
                .data(json!({ "sent": { "rows": m.counts.rows, "bytes": m.counts.bytes, "pieces": m.counts.pieces }, "arrived": a })));
        }
        there = Some(a);
        m.state = "checked".into();
        save(k, m, None)?;
    }
    if step(&m.state) < step("woken") {
        if step(&m.state) < step("waking") {
            let list: WakeList = serde_json::from_value(
                remote_call(c, &m.server, "transfer.waking", json!({ "workspace_id": m.ws }), None).await?,
            )?;
            if list.content != m.seen {
                return Err(Error::conflict("What would start there differs from what you saw here, so it was not switched on there.")
                    .recovery("It stays here as it was. Look at its list on the other engine and switch it on there, or move it again.")
                    .data(serde_json::to_value(&list)?));
            }
            m.state = "waking".into();
            save(k, m, None)?;
        }
        let r = remote_call(
            c,
            &m.server,
            "transfer.wake",
            json!({ "workspace_id": m.ws, "seen": m.seen, "keep": m.keep }),
            None,
        )
        .await;
        if let Err(e) = r {
            match awake_there(c, m).await {
                Some(true) => {}
                Some(false) => {
                    m.state = "checked".into();
                    save(k, m, Some(&e.message))?;
                    return Err(e);
                }
                None => return Err(Error::unavailable("The other engine stopped answering while it was being switched on there.")
                    .recovery("It is asleep here until that is known. Move it again when the other engine answers; it goes on from there.")),
            }
        }
        m.state = "woken".into();
        save(k, m, None)?;
    }
    gone_here(k, &m.ws)?;
    if let Some(f) = &m.file_id
        && let Ok(p) = transfer::path_of(k, f)
    {
        std::fs::remove_file(p).ok();
    }
    m.state = "archived".into();
    save(k, m, None)?;
    Ok(there)
}

/// Settle in the background what an engine that went quiet in the middle left half done.
pub(crate) fn settle_later(k: &Kernel) {
    let k = k.clone();
    tokio::spawn(async move { settle(&k).await });
}

/// Settle moves a stopped engine left half done: before `waking` it is awake here again; at
/// `waking` or after, the other engine is asked, again and again until it answers (it may be
/// starting too). Until then the copy here stays asleep.
pub async fn settle(k: &Kernel) {
    let mut wait = std::time::Duration::from_secs(1);
    let stop = k.stopping();
    loop {
        if settle_once(k).await + crate::workers::settle_once(k).await == 0 {
            return;
        }
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(wait) => {}
        }
        wait = (wait * 2).min(std::time::Duration::from_secs(300));
    }
}
/// How many moves are still waiting for the other engine to answer.
async fn settle_once(k: &Kernel) -> usize {
    let mut waiting = 0;
    let open: Vec<(String, String, String, String)> = k
        .db()
        .read(|c| {
            let mut q = c.prepare(
                "SELECT id, workspace_id, server_id, state FROM moves WHERE state NOT IN ('archived')",
            )?;
            Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap_or_default();
    for (id, ws, server, state) in open {
        if is_busy(&ws) {
            continue;
        }
        if step(&state) < step("waking") {
            if let Err(e) = wake_here(k, &ws) {
                tracing::error!(error = ?e, move_id = %id, "could not wake a workspace whose move stopped");
            }
            continue;
        }
        let c = k.ctx(Actor::System { name: "moves".into() }, None);
        let m = Move {
            id,
            ws: ws.clone(),
            server,
            state,
            file_id: None,
            upload_id: None,
            keep: Keep::default(),
            seen: String::new(),
            counts: Counts::default(),
        };
        match awake_there(&c, &m).await {
            Some(true) => {
                let _ = gone_here(k, &ws);
                let mut m = m;
                m.state = "archived".into();
                let _ = save(k, &m, None);
            }
            Some(false) if m.state == "waking" => {
                let _ = wake_here(k, &ws);
                let mut m = m;
                m.state = "checked".into();
                let _ = save(k, &m, Some("stopped while switching on there"));
            }
            Some(false) => {}
            None => {
                waiting += 1;
                tracing::warn!(move_id = %m.id, "a move is waiting for the other engine to answer");
            }
        }
    }
    waiting
}

pub fn register(o: &mut chausar_kernel::op::Registry) {
    o.add(
        Op::new(Effect::Admin, "servers.move_workspace", "Move a workspace to another engine")
            .describe("Move a workspace to another of your engines, files and work under way included: asleep here, checked there, switched on there as you chose, then archived here. Never awake in both. A broken move goes on from where it stopped.")
            .ui_only()
            .timeout(6 * 3600),
        |c: Ctx, i: MoveWorkspace| async move { move_now(&c, &i, &mut None).await },
    );
}

/// Move it now. `id` is set to the move's id as soon as there is one, also when it fails.
pub(crate) async fn move_now(c: &Ctx, i: &MoveWorkspace, id: &mut Option<String>) -> Result<Moved> {
    let _busy = Busy::take(&i.workspace_id).ok_or_else(already_moving)?;
    move_held(c, i, id).await
}
/// The same, for a caller that already holds the workspace as busy.
pub(crate) async fn move_held(c: &Ctx, i: &MoveWorkspace, id: &mut Option<String>) -> Result<Moved> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can move a workspace."));
    }
    if c.read(|db| hold::get(db, &i.workspace_id))?
        .is_some_and(|h| matches!(h.why, Why::Arrived | Why::PutBack))
    {
        return Err(Error::new(Code::NotAllowedNow, "This workspace is asleep since it arrived.")
            .recovery("Look at what would start and switch it on first, then move it."));
    }
    let mut m = open(&c.k, i)?;
    *id = Some(m.id.clone());
    let r = steps(c, &mut m).await;
    if let Err(e) = &r {
        if step(&m.state) < step("waking") {
            wake_here(&c.k, &m.ws)?;
        }
        save(&c.k, &m, Some(&e.message))?;
    }
    let there = r?;
    Ok(Moved {
        move_id: m.id,
        state: m.state,
        rows: m.counts.rows,
        bytes: m.counts.bytes,
        pieces: m.counts.pieces,
        there,
        archived_here: true,
        stays: c.read(transfer::stays)?,
    })
}
