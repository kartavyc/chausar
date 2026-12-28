//! Watched subjects: a page, a competitor or a market the owner names, or something Chausar keeps
//! itself (a record, a conversation, a record's date; see `inside`). Public product variants
//! have a separate hourly check (see `stock`). Page and search watches use existing tools daily,
//! within the monthly allowance of a paid tool, and mark outside text as such.
//!
//! The looking runs as an agent called `watcher`, never as the owner or as Chausar: it gets no more
//! than an agent would, so an address that could carry data out, or a paid call past the allowance,
//! stops and asks like any agent's.

mod inside;
mod stock;
pub(crate) use stock::FINDING as STOCK_RETURNED;

use crate::insights::{self, Finding, Suggestion};
use crate::util;
use chausar_kernel::machine;
use chausar_kernel::{
    Actor, Code, Ctx, Error, JobCtx, JobHandler, Kernel, Ms, NewEvent, NewJob, Op, Outcome, Result, Setup,
    Tx, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, Weak};

type LookLock = futures::lock::Mutex<()>;

/// Look now and the scheduled job may arrive together. Wait *before* checking the
/// last read so only one caller spends the allowance or replaces the baseline.
/// IDs are unique per watch. Keep no strong references after the last caller leaves.
fn look_lock(id: &str) -> Arc<LookLock> {
    static LOCKS: LazyLock<Mutex<HashMap<String, Weak<LookLock>>>> = LazyLock::new(Mutex::default);
    let mut locks = LOCKS.lock().unwrap_or_else(|err| err.into_inner());
    locks.retain(|_, lock| lock.strong_count() > 0);
    if let Some(existing) = locks.get(id).and_then(Weak::upgrade) {
        return existing;
    }
    let new = Arc::new(LookLock::new(()));
    locks.insert(id.to_owned(), Arc::downgrade(&new));
    new
}

pub const JOB: &str = "business.watch";
const HOUR: Ms = 3_600_000;
/// At most once a day; a little under, so a daily job that wakes a minute early still looks.
const EVERY: Ms = 20 * HOUR;
/// What Chausar keeps itself is read from its own tables, so it is looked at every hour.
const EVERY_INSIDE: Ms = 50 * 60_000;
/// The agent the looking runs as.
pub const WATCHER: &str = "watcher";
/// Search tools, in the order they are tried, and the connector that holds each one's allowance.
const SEARCH: &[(&str, &str)] = &[("exa.search", "exa"), ("firecrawl.search", "firecrawl")];

machine! {
    /// Something the owner asked Chausar to keep an eye on.
    WatchMachine: "watch" on "watches";
    states WatchState {
        Watching = "watching" ("Looked at once a day."),
        Paused = "paused" ("Not looked at until you turn it back on."),
        Removed = "removed" final ("No longer watched."),
    }
    events WatchEvent { Pause = "pause", Resume = "resume", Remove = "remove" }
    Watching: Pause => Paused, Remove => Removed;
    Paused: Resume => Watching, Remove => Removed;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Watched {
    pub id: String,
    pub subject: String,
    /// `page`, `restock`, `competitor`, `market`, `record`, `conversation` or `due`.
    pub kind: String,
    pub url: Option<String>,
    pub query: Option<String>,
    /// The record or conversation watched.
    pub target: Option<String>,
    /// For `due`: the record's date field.
    pub field: Option<String>,
    /// The research tool that looks.
    pub tool: String,
    pub state: String,
    pub last_checked_at: Option<Ms>,
    /// Where the last look read from.
    pub last_source: Option<String>,
    /// Why the last look found nothing, or could not look, in plain words.
    pub last_note: Option<String>,
    pub created_at: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WatchSave {
    /// What to call it: "Sharma Tailors", "Saree prices in Pune".
    pub subject: String,
    /// `page`, `restock`, `competitor`, `market`, `record`, `conversation` or `due`.
    pub kind: String,
    /// The record (for `record` and `due`) or conversation (`conversation`) to watch.
    #[serde(default)]
    pub target: Option<String>,
    /// For `due`: which date field of the record.
    #[serde(default)]
    pub field: Option<String>,
    /// A page to watch. Read for free.
    #[serde(default)]
    pub url: Option<String>,
    /// Search terms for a competitor or market, or the exact variant SKU, ID or name for `restock`.
    #[serde(default)]
    pub query: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WatchId {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Looked {
    /// Something really changed: it is now an insight on Home.
    pub raised: bool,
    pub watch: Watched,
}

const COLS: &str = "id, subject, kind, url, query, tool, state, last_checked_at, last_source, last_note, created_at, target, field";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Watched> {
    Ok(Watched {
        id: r.get(0)?,
        subject: r.get(1)?,
        kind: r.get(2)?,
        url: r.get(3)?,
        query: r.get(4)?,
        tool: r.get(5)?,
        state: r.get(6)?,
        last_checked_at: r.get(7)?,
        last_source: r.get(8)?,
        last_note: r.get(9)?,
        created_at: r.get(10)?,
        target: r.get(11)?,
        field: r.get(12)?,
    })
}

pub fn list(c: &Connection, ws: &str) -> Result<Vec<Watched>> {
    let mut q = c.prepare(&format!(
        "SELECT {COLS} FROM watches WHERE workspace_id=? AND state!='removed' ORDER BY created_at"
    ))?;
    Ok(q.query_map([ws], row)?.collect::<rusqlite::Result<_>>()?)
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Watched> {
    c.query_row(&format!("SELECT {COLS} FROM watches WHERE workspace_id=? AND id=?"), params![ws, id], row)
        .optional()?
        .ok_or_else(|| Error::not_found("watch", id))
}

pub fn schedule(tx: &Tx, ws: &str) -> Result<String> {
    tx.enqueue(NewJob::new(ws, JOB, json!({})).dedupe(format!("{JOB}:{ws}")).attempts(3))
}

pub fn schedule_all(k: &Kernel) -> Result<()> {
    let ids: Vec<String> = k.db().read(|c| {
        let mut q = c.prepare("SELECT id FROM workspaces WHERE state='active'")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    for ws in ids {
        k.db().write(|tx| {
            schedule(tx, &ws)?;
            if list(tx, &ws)?.iter().any(stock::active) {
                stock::schedule(tx, &ws)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// The tool that will look: a page is read for free; a search needs a service that is connected.
async fn tool_for(c: &Ctx, i: &WatchSave) -> Result<String> {
    if inside::is_inside(&i.kind) {
        let ws = c.workspace()?.to_string();
        let target = i.target.as_deref().map(str::trim).unwrap_or_default();
        c.read(|db| {
            match i.kind.as_str() {
                "conversation" => {
                    let known: i64 = db.query_row(
                        "SELECT count(*) FROM insight_threads WHERE workspace_id=? AND thread_id=?",
                        [ws.as_str(), target],
                        |r| r.get(0),
                    )?;
                    if known == 0 {
                        return Err(Error::invalid("That conversation is not in this workspace."));
                    }
                }
                _ => {
                    let o = crate::objects::load_visible(db, &ws, target)?;
                    if i.kind == "due" {
                        let t = crate::types::get(db, &ws, &o.type_)?;
                        let field = i.field.as_deref().unwrap_or_default();
                        if !t.fields.iter().any(|f| {
                            f.key == field && !f.removed && matches!(f.kind, crate::types::FieldKind::Date)
                        }) {
                            return Err(Error::invalid("Choose one of the record's dates to watch."));
                        }
                    }
                }
            }
            Ok(())
        })?;
        return Ok("records".into());
    }
    if i.url.as_deref().is_some_and(|u| !u.trim().is_empty()) {
        let u = i.url.as_deref().unwrap_or_default().trim();
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            return Err(Error::invalid("The page needs a full web address, starting with https://."));
        }
        return Ok("web.fetch".into());
    }
    if i.query.as_deref().is_none_or(|q| q.trim().is_empty()) {
        return Err(Error::invalid("Give a page to watch, or words to search for."));
    }
    for (tool, _) in SEARCH {
        if c.k.ops().get(tool).is_some() && connection(c, tool).await.is_some() {
            return Ok((*tool).into());
        }
    }
    Err(Error::new(Code::NotAllowedNow, "Watching a competitor or a market needs a search service.")
        .recovery("Connect Exa or Firecrawl in Connections and give it a monthly allowance, or watch a page instead."))
}

/// The ready connection of the service behind a search tool.
async fn connection(c: &Ctx, tool: &str) -> Option<Value> {
    let connector = SEARCH.iter().find(|(t, _)| *t == tool)?.1;
    c.k.ops().get("connections.list")?;
    let list = Box::pin(c.call("connections.list", json!({"connector": connector}))).await.ok()?;
    list.as_array()?.iter().find(|x| x.get("state").and_then(Value::as_str) == Some("ready")).cloned()
}

/// Whether a paid search may run now without asking: its monthly allowance has money left.
async fn allowance_left(c: &Ctx, tool: &str) -> std::result::Result<(), String> {
    let Some(conn) = connection(c, tool).await else {
        return Err("The search service is not connected any more.".into());
    };
    let id = conn.get("id").and_then(Value::as_str).unwrap_or_default();
    let a = Box::pin(c.call("connections.allowance", json!({"id": id}))).await.map_err(|e| e.message)?;
    if a.get("priced").and_then(Value::as_bool) == Some(false) {
        return Ok(());
    }
    match a.pointer("/left/minor").and_then(Value::as_i64) {
        Some(n) if n > 0 => Ok(()),
        Some(_) => Err("This month's allowance for the search service is used up.".into()),
        None => {
            Err("The search service has no monthly allowance, so Chausar does not look by itself.".into())
        }
    }
}

/// Text as compared: lines without extra space, and without lines that are only figures or dates,
/// which change on many pages every day.
fn lines(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| l.split(' ').filter(|w| w.chars().any(char::is_alphabetic)).count() >= 3)
        .collect()
}

/// Mark text from outside so nothing in it can pass for Chausar or close the mark.
fn outside(source: &str, text: &str) -> String {
    let source: String =
        source.chars().filter(|c| c.is_alphanumeric() || " ._:/-".contains(*c)).take(200).collect();
    format!("<outside source=\"{source}\">\n{}\n</outside>", text.replace('<', "‹"))
}

fn cut(s: &str, n: usize) -> String {
    let s: String = s.chars().take(n).collect();
    s
}

/// What one look found: the lines or results to keep, where from, and which of them are new.
struct Look {
    keep: BTreeSet<String>,
    source: String,
}

async fn read(c: &Ctx, w: &Watched) -> Result<Look> {
    if w.tool == "web.fetch" {
        let url = w.url.clone().unwrap_or_default();
        let v = Box::pin(c.call("web.fetch", json!({"url": url}))).await?;
        let text = v.get("text").and_then(Value::as_str).unwrap_or_default();
        return Ok(Look { keep: lines(text), source: url });
    }
    let v = Box::pin(c.call(&w.tool, json!({"query": w.query, "limit": 10}))).await?;
    let keep = v
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let url = r.get("url").and_then(Value::as_str)?;
            let title = r.get("title").and_then(Value::as_str).unwrap_or_default();
            Some(format!("{title} {url}"))
        })
        .collect();
    Ok(Look { keep, source: w.tool.clone() })
}

/// Keep the digest stable on a rescan. Each change incorporates the last
/// occurrence, so even A -> B -> A -> B has three distinct fingerprints. A
/// baseline from older versions already has a digest and needs no conversion.
struct Baseline {
    text: Option<String>,
    digest: Option<String>,
}

impl Baseline {
    fn load(db: &Connection, ws: &str, id: &str) -> Result<Self> {
        Ok(db.query_row(
            "SELECT last_text,last_digest FROM watches WHERE workspace_id=? AND id=?",
            params![ws, id],
            |r| Ok(Self { text: r.get(0)?, digest: r.get(1)? }),
        )?)
    }

    fn next(&self, text: &str) -> String {
        if self.text.as_deref() == Some(text)
            && let Some(digest) = &self.digest
        {
            return digest.clone();
        }
        util::sha256_hex(format!("{}:{text}", self.digest.as_deref().unwrap_or_default()).as_bytes())
    }
}

/// Look at one watch now if a day has passed since the last look. Returns whether it raised an
/// insight. The first look only remembers; a change needs something to compare with.
pub async fn look(c: &Ctx, id: &str) -> Result<bool> {
    look_when(c, id, false).await
}

/// As `look`; `asked` is a person pressing Look now, which reads what Chausar keeps itself at once
/// (a page still waits its day: reading it reaches outside).
async fn look_when(c: &Ctx, id: &str, asked: bool) -> Result<bool> {
    let lock = look_lock(id);
    let _held = lock.lock().await;
    let ws = c.workspace()?.to_string();
    let now = c.k.now();
    let w = c.read(|db| get(db, &ws, id))?;
    if w.kind == stock::KIND {
        return stock::look(c, &ws, &w, now).await;
    }
    let every = match (inside::is_inside(&w.kind), asked) {
        (true, true) => 0,
        (true, false) => EVERY_INSIDE,
        _ => EVERY,
    };
    if w.state != "watching" || w.last_checked_at.is_some_and(|t| now - t < every) {
        return Ok(false);
    }
    if inside::is_inside(&w.kind) {
        return look_inside(c, &ws, &w, now);
    }
    let note = |n: Option<String>| {
        c.write(|tx| {
            tx.execute(
                "UPDATE watches SET last_checked_at=?, last_note=?, updated_at=? WHERE id=?",
                params![now, n, now, id],
            )?;
            announce(tx, &ws, id, "looked")
        })
    };
    if w.tool != "web.fetch"
        && let Err(why) = allowance_left(c, &w.tool).await
    {
        note(Some(why))?;
        return Ok(false);
    }
    let baseline = c.read(|db| Baseline::load(db, &ws, id))?;
    let found = match read(c, &w).await {
        Ok(l) => l,
        Err(e) => {
            note(Some(match e.code {
                Code::ApprovalRequired => {
                    let note = "Waiting for your yes to look.";
                    note.into()
                }
                _ => e.message,
            }))?;
            return Ok(false);
        }
    };
    let before: Option<BTreeSet<String>> =
        baseline.text.as_deref().and_then(|b| serde_json::from_str(b).ok());
    let text = serde_json::to_string(&found.keep)?;
    let digest = baseline.next(&text);
    let added: Vec<&String> = before.as_ref().map(|b| found.keep.difference(b).collect()).unwrap_or_default();
    let removed = before.as_ref().map_or(0, |b| b.difference(&found.keep).count());
    let page = w.tool == "web.fetch";
    let changed = before.is_some() && (!added.is_empty() || (page && removed > 0));
    let finding = if changed {
        let title =
            if page { told(&w.subject) } else { format!("{} new results about {}", added.len(), w.subject) };
        let shown: Vec<String> = added.iter().take(5).map(|l| cut(l, 240)).collect();
        let gone: Vec<String> = before
            .as_ref()
            .map(|b| b.difference(&found.keep).take(3).map(|l| cut(l, 240)).collect())
            .unwrap_or_default();
        let quote = |v: &[String]| v.iter().map(|l| format!("“{l}”")).collect::<Vec<_>>().join("\n");
        // Before and after, both as found there: outside text, never Chausar's own words.
        let mut body = format!("From {}, as found there (outside text).", found.source);
        if !gone.is_empty() {
            body.push_str(&format!("\nBefore:\n{}", quote(&gone)));
        }
        if !shown.is_empty() {
            body.push_str(&format!("\nNow:\n{}", quote(&shown)));
        } else {
            body.push_str(&format!("\n{removed} lines were taken off the page and nothing new was added."));
        }
        let brief = format!(
            "{} changed. Look at what changed and say in a few lines what it means for the business and what to do, if anything.\n\n{}",
            w.subject,
            outside(&found.source, &shown.join("\n"))
        );
        let f = Finding {
            kind: "watch_change".into(),
            key: format!("watch:{}", w.id),
            fingerprint: digest.clone(),
            title,
            body,
            severity: "low".into(),
            evidence: vec![w.id.clone()],
            suggestion: Some(Suggestion {
                title: "Ask the team to look into it".into(),
                op: "tasks.create".into(),
                input: json!({"title": format!("Look into what changed: {}", w.subject), "brief": brief}),
            }),
            worth: None,
        };
        Some(f)
    } else {
        None
    };
    let n = if before.is_none() {
        Some("First look: remembered as it is, to compare with tomorrow.".to_string())
    } else if changed {
        None
    } else {
        Some("No change since the last look.".to_string())
    };
    // Only the caller that replaces this exact baseline can publish the change.
    c.write(|tx| {
        let saved = tx.execute(
            "UPDATE watches SET last_checked_at=?, last_digest=?, last_text=?, last_source=?, last_note=?, updated_at=?
             WHERE workspace_id=? AND id=? AND state='watching' AND last_digest IS ? AND last_text IS ?",
            params![now, digest, text, found.source, n, now, ws, id, baseline.digest, baseline.text],
        )?;
        if saved == 0 {
            return Ok(false);
        }
        let raised = match finding {
            Some(f) => insights::raise_external(tx, &ws, f)?.is_some(),
            None => {
                // A search only reports additions. Removed results still invalidate its old notice.
                if removed > 0 {
                    insights::clear_open(tx, &ws, &format!("watch:{id}"))?;
                }
                false
            }
        };
        announce(tx, &ws, id, "looked")?;
        Ok(raised)
    })
}

/// The title of a change, in words the screens can say in Hindi.
fn told(subject: &str) -> String {
    let said = format!("{subject} has changed");
    said
}

/// A record, conversation or date: read from this workspace's own tables, and told once per change
/// with each line that changed, before and after. The first look only remembers.
fn look_inside(c: &Ctx, ws: &str, w: &Watched, now: Ms) -> Result<bool> {
    let id = w.id.as_str();
    let now_ms = now;
    c.write(|tx| {
        if get(tx, ws, id)?.state != "watching" {
            return Ok(false);
        }
        let p = util::place(tx, ws)?;
        let today = util::fmt_date(p.day(now));
        let Some(lines) = inside::look(tx, ws, w, &today)? else {
            insights::clear_open(tx, ws, &format!("watch:{id}"))?;
            let note = "It is no longer there: it was deleted, merged or forgotten.";
            tx.execute(
                "UPDATE watches SET last_checked_at=?, last_note=?, updated_at=? WHERE id=?",
                params![now, note, now, id],
            )?;
            announce(tx, ws, id, "looked")?;
            return Ok(false);
        };
        let baseline = Baseline::load(tx, ws, id)?;
        let before: Option<std::collections::BTreeMap<String, String>> =
            baseline.text.as_deref().and_then(|b| serde_json::from_str(b).ok());
        let text = serde_json::to_string(&lines)?;
        let digest = baseline.next(&text);
        let changes = before.as_ref().map(|b| inside::changes(b, &lines)).unwrap_or_default();
        let mut raised = false;
        if !changes.is_empty() {
            let body = changes
                .iter()
                .map(|(k, was, now)| format!("{k}: {} → {}", spoken(was, p.day(now_ms)), spoken(now, p.day(now_ms))))
                .collect::<Vec<_>>()
                .join("\n");
            let target = w.target.clone().unwrap_or_default();
            let suggestion = (w.kind != "conversation").then(|| Suggestion {
                title: "Open it".into(),
                op: "objects.get".into(),
                input: json!({"id": target}),
            });
            let f = Finding {
                kind: "watch_change".into(),
                key: format!("watch:{id}"),
                fingerprint: digest.clone(),
                title: told(&w.subject),
                body,
                severity: "low".into(),
                evidence: vec![target, w.id.clone()],
                suggestion,
                worth: None,
            };
            raised = insights::raise_external(tx, ws, f)?.is_some();
        }
        let note = if before.is_none() {
            Some("First look: remembered as it is, to compare with the next.")
        } else if changes.is_empty() {
            Some("No change since the last look.")
        } else {
            None
        };
        tx.execute(
            "UPDATE watches SET last_checked_at=?, last_digest=?, last_text=?, last_source=NULL, last_note=?, updated_at=? WHERE id=?",
            params![now, digest, text, note, now, id],
        )?;
        announce(tx, ws, id, "looked")?;
        Ok(raised)
    })
}

/// What starts by itself when a held workspace wakes: each watch that is on.
pub fn waking(c: &Connection, ws: &str) -> Result<Vec<chausar_kernel::hold::Waking>> {
    use chausar_kernel::hold::{Otherwise, Waking, WakingKind};
    Ok(list(c, ws)?
        .into_iter()
        .filter(|w| w.state == "watching")
        .map(|w| Waking {
            id: format!("business:watch:{}", w.id),
            kind: WakingKind::Schedule,
            title: format!("Watching {}", w.subject),
            detail: if w.kind == stock::KIND {
                stock::WAKE_DETAIL
            } else {
                "Looks at it once a day and tells you when it changes."
            }
            .into(),
            next_at: None,
            otherwise: Otherwise::Off,
        })
        .collect())
}

/// Pause every watch the owner did not keep.
pub fn wake(tx: &Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
    for w in list(tx, ws)?.into_iter().filter(|w| w.state == "watching") {
        if !keep.keeps(&format!("business:watch:{}", w.id)) {
            tx.advance::<WatchMachine>(&w.id, WatchEvent::Pause, Some("not kept when the workspace woke"))?;
            insights::clear_open(tx, ws, &format!("watch:{}", w.id))?;
        } else if w.kind == stock::KIND {
            stock::start(tx, ws, &w)?;
        }
    }
    Ok(())
}

/// The context the watcher looks with: an agent, so it never has the owner's authority.
pub fn watcher(k: &Kernel, ws: &str, id: &str) -> Ctx {
    k.ctx(Actor::Agent { agent_id: WATCHER.into(), run_id: format!("watch_{id}") }, Some(ws))
}

struct Job;
#[async_trait::async_trait]
impl JobHandler for Job {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let ws = j.workspace()?.to_string();
        let restock = j.job.payload["restock"] == true;
        let ids: Vec<String> = j.read(|c| {
            Ok(list(c, &ws)?
                .into_iter()
                .filter(|w| (w.kind == stock::KIND) == restock && w.state == "watching")
                .map(|w| w.id)
                .collect())
        })?;
        for id in ids {
            // One watch that cannot be looked at does not stop the others.
            if let Err(e) = look(&watcher(&j.k, &ws, &id), &id).await {
                tracing::warn!(watch = %id, error = %e.message, "watch look failed");
            }
        }
        let now = j.k.now();
        if restock {
            return stock::wait(&j, &ws, now);
        }
        let p = j.read(|c| util::place(c, &ws))?;
        // Once a day, at ten in the morning workspace time; every hour while something Chausar
        // keeps itself is watched.
        let mut next = p.start_of(p.day(now) + chrono::Days::new(1)) + 10 * HOUR;
        let inside: bool = j.read(|c| {
            Ok(list(c, &ws)?.iter().any(|w| w.state == "watching" && inside::is_inside(&w.kind)))
        })?;
        if inside {
            next = next.min(now + HOUR);
        }
        Ok(Outcome::Again { at: next })
    }
}

fn step(c: &Ctx, id: &str, ev: WatchEvent) -> Result<Watched> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        let w = get(tx, &ws, id)?;
        tx.advance::<WatchMachine>(id, ev, None)?;
        // Asked to stop: what it last told is settled too, and its notice goes with it.
        if !matches!(ev, WatchEvent::Resume) {
            insights::clear_open(tx, &ws, &format!("watch:{id}"))?;
        } else if w.kind == stock::KIND {
            stock::start(tx, &ws, &w)?;
        }
        announce(tx, &ws, id, "changed")?;
        get(tx, &ws, id)
    })
}

/// So open screens see the list change. Only the id: no subject or page text in events.
fn announce(tx: &Tx, ws: &str, id: &str, kind: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "watches", kind, id, json!({})))?;
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.machine::<WatchMachine>();
    s.job(JOB, Job);
    let o = &mut s.ops;
    o.add(
        Op::read("watches.list", "What Chausar watches for you").facts_in(crate::says::of("watches.list")),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| list(db, &ws))
        },
    );
    o.add(
        Op::write("watches.save", "Watch a page, a competitor, a market, a record, a conversation or a date").facts_in(crate::says::of("watches.save"))
            .describe("Watch a subject for changes, or set kind restock to check a public product variant every hour.")
            .ui_only(),
        |c: Ctx, i: WatchSave| async move {
            let ws = c.workspace()?.to_string();
            let subject = i.subject.trim().to_string();
            if subject.is_empty() || subject.chars().count() > 120 {
                return Err(Error::invalid("Give it a short name, up to 120 letters."));
            }
            if !["page", "competitor", "market", stock::KIND].contains(&i.kind.as_str()) && !inside::is_inside(&i.kind) {
                return Err(Error::invalid("Say whether it is a page, a competitor or a market."));
            }
            if i.kind == stock::KIND {
                stock::validate(&i)?;
            }
            let tool = tool_for(&c, &i).await?;
            let id = new_id("wch");
            c.write(|tx| {
                if matches!(i.kind.as_str(), "record" | "due") {
                    let target = i.target.as_deref().map(str::trim).unwrap_or_default();
                    crate::objects::load_visible(tx, &ws, target)?;
                }
                let n: i64 = tx.query_row(
                    "SELECT count(*) FROM watches WHERE workspace_id=? AND state!='removed'",
                    [&ws],
                    |r| r.get(0),
                )?;
                if n >= 20 {
                    return Err(Error::new(Code::NotAllowedNow, "Twenty things are watched already.")
                        .recovery("Remove one you no longer need first."));
                }
                tx.execute(
                    "INSERT INTO watches(id, workspace_id, subject, kind, url, query, tool, state, created_at, updated_at, target, field) VALUES(?,?,?,?,?,?,?,'watching',?,?,?,?)",
                    params![id, ws, subject, i.kind, i.url.as_deref().map(str::trim), i.query.as_deref().map(str::trim), tool, tx.now, tx.now, i.target.as_deref().map(str::trim), i.field.as_deref()],
                )?;
                let watch = get(tx, &ws, &id)?;
                if watch.kind == stock::KIND {
                    stock::start(tx, &ws, &watch)?;
                } else {
                    schedule(tx, &ws)?;
                }
                announce(tx, &ws, &id, "added")?;
                Ok(watch)
            })
        },
    );
    o.add(
        Op::write("watches.pause", "Stop watching for now")
            .facts_in(crate::says::of("watches.pause"))
            .ui_only(),
        |c: Ctx, i: WatchId| async move { step(&c, &i.id, WatchEvent::Pause) },
    );
    o.add(
        Op::write("watches.resume", "Watch again").facts_in(crate::says::of("watches.resume")).ui_only(),
        |c: Ctx, i: WatchId| async move { step(&c, &i.id, WatchEvent::Resume) },
    );
    o.add(
        Op::write("watches.remove", "Stop watching").facts_in(crate::says::of("watches.remove")).ui_only(),
        |c: Ctx, i: WatchId| async move { step(&c, &i.id, WatchEvent::Remove) },
    );
    o.add(
        Op::write("watches.look", "Look now")
            .facts_in(crate::says::of("watches.look"))
            .describe("Looks now unless it was looked at in the last day.")
            .ui_only(),
        |c: Ctx, i: WatchId| async move {
            let ws = c.workspace()?.to_string();
            let raised = look_when(&watcher(&c.k, &ws, &i.id), &i.id, true).await?;
            let w = c.read(|db| get(db, &ws, &i.id))?;
            Ok(Looked { raised, watch: w })
        },
    );
}

/// A day, or a day and a time, as a person says it; the stored lines keep the machine form, so a
/// change in how it is said is never taken for a change in the thing.
fn spoken(v: &str, today: chrono::NaiveDate) -> String {
    match v.split_once(' ') {
        Some((day, time)) if util::parse_date(day).is_ok() => {
            format!("{} {time}", util::spoken_day(day, today))
        }
        _ => util::spoken_day(v, today),
    }
}
