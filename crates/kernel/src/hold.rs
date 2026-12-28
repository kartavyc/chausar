//! A workspace held asleep for transfer, restore or an operator pause.
//! Operator pauses stop open runs and discard automatic delivery of events from the pause.
//!
//! During transfer and restore, nothing acts in it by itself, and this is enforced here, at the
//! points everything passes, not by asking each module:
//!
//! - its jobs are not leased (`job::Runner::claim`), except `kernel.forget_again`;
//! - `Ctx::call` and approved calls refuse every actor that is not a person (agents, workflows and
//!   Chausar's own steps), and `Ctx::external` refuses them too, so nothing reaches outside;
//! - subscribers do not see its events; they are kept in `held_events` and given to them, in
//!   order, once it wakes (an inbound message waits instead of being answered).
//!
//! The owner, and people by their role, can look at everything and change it. Waking is the
//! owner's act on the arrival page: every module names what would start (`Module::waking`), the
//! owner sees it, and `Kernel::wake` switches on exactly what was shown, with each module's
//! default (`Module::wake`) for whatever the owner did not keep as it was.

mod operator;
pub(crate) use operator::{Delivery, delivery, guarded, register};
pub use operator::{paused, require_running};

use crate::db::Tx;
use crate::{Code, Error, Kernel, Ms, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) const MIGRATION: &str = "CREATE TABLE holds(workspace_id TEXT PRIMARY KEY, why TEXT NOT NULL, since INTEGER NOT NULL) STRICT;
CREATE TABLE held_events(subscriber TEXT NOT NULL, seq INTEGER NOT NULL, workspace_id TEXT NOT NULL, PRIMARY KEY(subscriber, seq)) STRICT;";

/// Why a workspace is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Brought in from a file or another engine; waiting for the owner to look and switch it on.
    Arrived,
    /// Leaving this engine for another one of the owner's.
    Leaving,
    /// Gone to another engine, which is now the one that works in it.
    Left,
    /// The data was put back from an older copy (`mark`); waiting for the owner to look and switch
    /// it on. What left after the copy was made is unknown.
    PutBack,
    /// The owner stopped work here. Only a matching operator resume may release it.
    Operator,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub workspace_id: String,
    pub why: Why,
    pub since: Ms,
}

pub fn put(tx: &Tx, ws: &str, why: Why) -> Result<()> {
    if (why == Why::Operator && is_held(tx, ws)?) || (why != Why::PutBack && paused(tx, ws)?) {
        return Err(operator::protected());
    }
    tx.execute(
        "INSERT INTO holds(workspace_id,why,since) VALUES(?,?,?) ON CONFLICT(workspace_id) DO UPDATE SET why=excluded.why",
        params![ws, crate::db::enum_str(&why)?, tx.now],
    )?;
    tx.emit(crate::NewEvent::new(ws, "holds", "held", ws, serde_json::json!({ "why": why })))?;
    Ok(())
}
/// Let it work again. Events kept while it slept go to their subscribers next.
pub fn lift(tx: &Tx, ws: &str) -> Result<()> {
    require_running(tx, ws)?;
    release(tx, ws)
}

fn release(tx: &Tx, ws: &str) -> Result<()> {
    if tx.execute("DELETE FROM holds WHERE workspace_id=?", [ws])? > 0 {
        tx.emit(crate::NewEvent::new(ws, "holds", "lifted", ws, serde_json::json!({})))?;
    }
    Ok(())
}
pub fn get(c: &Connection, ws: &str) -> Result<Option<Hold>> {
    Ok(c.query_row("SELECT workspace_id, why, since FROM holds WHERE workspace_id=?", [ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })
    .optional()?
    .map(|(workspace_id, why, since)| Hold {
        workspace_id,
        why: serde_json::from_value(serde_json::Value::String(why)).unwrap_or(Why::Arrived),
        since,
    }))
}
pub fn is_held(c: &Connection, ws: &str) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM holds WHERE workspace_id=?)", [ws], |r| r.get(0))?)
}
pub(crate) fn asleep(ws: &str) -> Error {
    Error::new(Code::NotAllowedNow, "This workspace is asleep, so nothing acts in it by itself.")
        .recovery("The owner can look at what would start and switch it on in Settings, Data.")
        .detail(format!("held workspace {ws}"))
}

/// One thing that would start when a workspace wakes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Waking {
    /// Stable on every engine: `<module>:<kind>:<record id>`.
    pub id: String,
    pub kind: WakingKind,
    /// What it is, in the owner's words.
    pub title: String,
    /// What it would do, in the owner's words.
    pub detail: String,
    /// When it would next start by itself, if it runs on a schedule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Ms>,
    /// What happens to it unless the owner keeps it as it was.
    pub otherwise: Otherwise,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WakingKind {
    Rule,
    Agent,
    Workflow,
    Routine,
    Sequence,
    Message,
    Share,
    Connection,
    Consent,
    Program,
    Schedule,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Otherwise {
    /// Switched off.
    Off,
    /// The agent works at Prepare: it does the work inside Chausar and asks before anything leaves.
    Prepare,
    /// A yes given before no longer counts; it is asked again.
    Void,
    /// Starts as it is shown.
    AsShown,
}
/// What the owner chose to keep as it was.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Keep {
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub ids: Vec<String>,
}
impl Keep {
    pub fn keeps(&self, id: &str) -> bool {
        self.all || self.ids.iter().any(|i| i == id)
    }
}
/// Everything that would start, from every module, and what it was made from.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WakeList {
    pub workspace_id: String,
    pub hold: Option<Hold>,
    pub items: Vec<Waking>,
    /// Modules that have no `waking` hook, so nobody checked what they would start.
    pub not_checked: Vec<String>,
    /// A hash of `items`: the owner's choice is for exactly this list (`Facts.content`).
    pub content: String,
}

/// The kernel's own: rules that allow without asking.
fn own(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut q = c.prepare(
        "SELECT id, title, rule, scope, limits FROM policies WHERE workspace_id=? AND enabled=1 AND rule='allow' ORDER BY id",
    )?;
    let rows: Vec<(String, String, String, String, String)> = q
        .query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (id, title, rule, scope, limits) in rows {
        let rule =
            serde_json::from_value(serde_json::Value::String(rule)).unwrap_or(crate::policy::Rule::Allow);
        let scope: crate::policy::Scope = serde_json::from_str(&scope).unwrap_or_default();
        let limits: crate::policy::Limits = serde_json::from_str(&limits).unwrap_or_default();
        out.push(Waking {
            id: format!("kernel:rule:{id}"),
            kind: WakingKind::Rule,
            title,
            detail: crate::policy::describe(rule, &scope, &limits),
            next_at: None,
            otherwise: Otherwise::Off,
        });
    }
    Ok(out)
}
fn own_wake(tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
    for item in own(tx, ws)? {
        if !keep.keeps(&item.id) {
            let id = item.id.trim_start_matches("kernel:rule:");
            tx.execute(
                "UPDATE policies SET enabled=0, updated_at=? WHERE id=? AND workspace_id=?",
                params![tx.now, id, ws],
            )?;
        }
    }
    Ok(())
}

impl Kernel {
    pub fn is_held(&self, ws: &str) -> bool {
        self.db().read(|c| is_held(c, ws)).unwrap_or(true)
    }
    /// What would start if the workspace woke now, from the kernel and every module.
    pub fn waking(&self, c: &Connection, ws: &str) -> Result<WakeList> {
        let mut items = own(c, ws)?;
        let mut not_checked = vec![];
        for m in self.modules() {
            match m.waking(c, ws).map_err(|e| e.detail(format!("what would start in {}", m.name())))? {
                Some(mut list) => items.append(&mut list),
                None => not_checked.push(m.name().to_string()),
            }
        }
        items.sort_by(|a, b| a.id.cmp(&b.id));
        let content = hex::encode(Sha256::digest(serde_json::to_vec(&(&items, &not_checked))?));
        Ok(WakeList { workspace_id: ws.into(), hold: get(c, ws)?, items, not_checked, content })
    }
    /// Switch a held workspace on, the owner having seen the list whose hash is `seen`. Anything not
    /// kept takes its module's default. If the list changed since, nothing changes and the answer
    /// is `conflict` with the new list in `data`.
    pub fn wake(&self, actor: &str, ws: &str, seen: &str, keep: &Keep) -> Result<WakeList> {
        self.db().write_as(actor, |tx| {
            require_running(tx, ws)?;
            let now = self.waking(tx, ws)?;
            if now.hold.is_none() {
                return Err(Error::conflict("This workspace is already awake."));
            }
            if now.content != seen {
                return Err(Error::conflict(
                    "Something changed since you looked, so nothing was switched on.",
                )
                .recovery("Look at the list again, then switch it on.")
                .data(serde_json::to_value(&now)?));
            }
            own_wake(tx, ws, keep)?;
            for m in self.modules() {
                m.wake(tx, ws, keep).map_err(|e| e.detail(format!("waking {}", m.name())))?;
            }
            release(tx, ws)?;
            Ok(now)
        })
    }
}
