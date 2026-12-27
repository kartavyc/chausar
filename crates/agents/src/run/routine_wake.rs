//! Work that waits for a routine. The routine keeps reporting where it always does; the chat that
//! waits gets one card that follows the time it waited for, and its work goes on when that ends.
//! Both are records, so a restart picks up where it was. A person's own wait is the same card with
//! no work behind it (`routine_follow`).

use super::live::Live;
use super::waits::{self, WaitEvent, WaitKind, WaitMachine, kind};
use super::{Run, RunKind, routine_follow};
use crate::mark::inline;
use crate::own::{Told, told};
use crate::types::{CardKind, Part, brief};
use crate::{agent, only, untrusted};
use chausar_kernel::check_in::{OccurrenceState, RoutineWatch};
use chausar_kernel::{
    ById, Code, Ctx, Error, Event, Kernel, Ms, NewEvent, Op, Result, Setup, Subscriber, Tx, new_id,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// What an agent must be allowed to read to be told what a routine came to.
const READS: &str = "routines.history";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineCardStatus {
    /// The time it waits for has not started.
    Waiting,
    Running,
    /// Under way, and held for a time, a person, an app or an event.
    Held,
    Done,
    Failed,
    Stopped,
    /// Nothing is coming: the work stopped waiting, or the routine will not run again.
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineCard {
    pub routine_id: String,
    pub title: String,
    pub status: RoutineCardStatus,
    /// What it reported, or why it did not work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    pub paused: bool,
    /// The routine's next time, while this card still waits for one to start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Ms>,
}

struct Wake {
    id: String,
    workspace_id: String,
    run_id: String,
    wait_id: String,
    routine_id: String,
    occurrence_id: Option<String>,
    mark: i64,
}
fn load(r: &Row) -> rusqlite::Result<Wake> {
    Ok(Wake {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        run_id: r.get("run_id")?,
        wait_id: r.get("wait_id")?,
        routine_id: r.get("routine_id")?,
        occurrence_id: r.get("occurrence_id")?,
        mark: r.get("mark")?,
    })
}
fn key(routine: &str) -> String {
    format!("routine:{routine}")
}
fn open(db: &Connection, wait: &str) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM run_waits WHERE id=? AND state='open')", [wait], |r| {
        r.get(0)
    })?)
}
/// The times this work has already had a card for, so waiting again means the next one.
fn seen(db: &Connection, run: &str, routine: &str) -> Result<Vec<String>> {
    let mut q = db.prepare_cached(
        "SELECT occurrence_id FROM routine_wakes WHERE run_id=? AND routine_id=? AND occurrence_id IS NOT NULL",
    )?;
    Ok(q.query_map([run, routine], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// `runs.wait` with a routine: put its card in this chat and hold the work until it has run.
pub(crate) fn wait(c: &Ctx, run: &Run, routine: &str, until: Ms) -> Result<Told> {
    let gone = || Error::invalid("Routines are not available here.");
    let watch = c.k.ext::<RoutineWatch>().ok_or_else(gone)?;
    let ws = run.workspace_id.clone();
    let profile = c.read(|db| Ok(agent::get(db, &run.agent_id)?.profile))?;
    if !(profile.tools.is_empty() || only::within(Some(&profile.tools), READS))
        || !only::within(run.tools.as_deref(), READS)
    {
        return Err(Error::new(Code::Denied, "This work may not read what routines report."));
    }
    let key = key(routine);
    if run.waiting.iter().any(|w| w.key == key)
        || c.read(|db| waits::open(db, &run.id))?.iter().any(|w| w.key == key)
    {
        return Ok(told("You are already waiting for that routine. End your turn and you will be told."));
    }
    let writer =
        c.k.ext::<Live>()
            .and_then(|l| l.writer(&run.id))
            .ok_or_else(|| Error::new(Code::Cancelled, "This work was stopped."))?;
    let id = new_id("rwk");
    let card = Part::Card { kind: CardKind::Routine, id: id.clone() };
    writer.question(c, &id, &card, |tx| {
        let info = (watch.routine)(tx, &ws, routine)?.ok_or_else(|| Error::not_found("routine", routine))?;
        // A routine's own work waiting for that routine would hold it open for ever.
        if run.kind == RunKind::Ask
            && let Some(own) = crate::ask::routine_run(&run.actor)
            && (watch.occurrence)(tx, &ws, routine, own)?.is_some()
        {
            return Err(Error::invalid("This work is part of that routine, so it cannot wait for it."));
        }
        let occurrence = (watch.follow)(tx, &ws, routine, &run.id, None, &seen(tx, &run.id, routine)?)?;
        if occurrence.is_none() && info.over {
            return Err(Error::invalid("That routine will not run again.")
                .recovery("Give it a new time or run it now, then wait for it."));
        }
        let wait = waits::on(tx, run, WaitKind::Routine, &key, &brief(&info.title, 140), Some(until))?;
        tx.execute(
            "INSERT INTO routine_wakes(id,workspace_id,run_id,conversation_id,wait_id,routine_id,occurrence_id,mark,created_at)
             VALUES(?,?,?,?,?,?,?,?,?)",
            params![id, ws, run.id, run.conversation_id, wait, routine, occurrence, info.mark, tx.now],
        )?;
        let wake = tx.query_row("SELECT * FROM routine_wakes WHERE id=?", [&id], load)?;
        follow(tx, &watch, &wake)
    })?;
    Ok(told(
        "Waiting. This chat shows the routine as it goes, and it still reports where it always does. End your turn now; you continue when it has run.",
    ))
}

/// Bind the card to the time it waited for, and tell the work once that has ended. Safe to repeat:
/// only a wait that is still open is ever met.
fn follow(tx: &Tx, watch: &RoutineWatch, w: &Wake) -> Result<()> {
    if !open(tx, &w.wait_id)? {
        return Ok(());
    }
    let (ws, routine) = (&w.workspace_id, &w.routine_id);
    let info = (watch.routine)(tx, ws, routine)?;
    let mut occurrence = w.occurrence_id.clone();
    if occurrence.is_none() {
        let seen = seen(tx, &w.run_id, routine)?;
        occurrence = (watch.follow)(tx, ws, routine, &w.run_id, Some(w.mark), &seen)?;
        if occurrence.is_some() {
            tx.execute("UPDATE routine_wakes SET occurrence_id=? WHERE id=?", params![occurrence, w.id])?;
            tx.emit(NewEvent::new(ws, "runs", "routine_card", &w.run_id, json!({ "card": w.id })))?;
        }
    }
    let name = inline("routine", info.as_ref().map_or("removed", |i| &i.title));
    let text = match occurrence {
        Some(id) => {
            let Some(o) = (watch.occurrence)(tx, ws, routine, &id)? else { return Ok(()) };
            let said = |label: &str| {
                o.said.as_deref().map_or_else(String::new, |s| format!("\n{}", untrusted(label, s)))
            };
            match o.state {
                OccurrenceState::Running | OccurrenceState::Held => return Ok(()),
                OccurrenceState::Done => {
                    format!("The routine you were waiting for has run: {name}.{}", said("its report"))
                }
                OccurrenceState::Failed => format!(
                    "The routine you were waiting for did not work: {name}. Do not repeat anything it may have done outside Chausar.{}",
                    said("why")
                ),
                OccurrenceState::Stopped => {
                    format!("The routine you were waiting for was stopped before it finished: {name}.")
                }
            }
        }
        None if info.as_ref().is_none_or(|i| i.over) => {
            format!(
                "The routine you were waiting for will not run again: {name}. Decide what to do without it."
            )
        }
        None => return Ok(()),
    };
    tx.advance::<WaitMachine>(&w.wait_id, WaitEvent::Meet, None)?;
    waits::tell(tx, &w.run_id, kind::NEWS, Some(&key(routine)), &text)?;
    Ok(())
}

/// Hears of routines and their runs. Delivery is at least once and in order, also after a restart.
struct Follow;
#[async_trait::async_trait]
impl Subscriber for Follow {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let column = match e.topic.as_str() {
            "routines" => "routine_id",
            "workflow_runs" => "occurrence_id",
            _ => return Ok(()),
        };
        let Some(watch) = k.ext::<RoutineWatch>() else { return Ok(()) };
        if column == "routine_id" {
            routine_follow::bind(k, &watch, &e.entity_id)?;
        }
        let sql = format!(
            "SELECT * FROM routine_wakes k WHERE {column}=?
             AND EXISTS(SELECT 1 FROM run_waits w WHERE w.id=k.wait_id AND w.state='open') ORDER BY created_at, id"
        );
        let ids = |db: &Connection| -> Result<Vec<String>> {
            let mut q = db.prepare(&sql)?;
            Ok(q.query_map([&e.entity_id], |r| r.get("id"))?.collect::<rusqlite::Result<_>>()?)
        };
        if k.db().read(ids)?.is_empty() {
            return Ok(());
        }
        k.db().write(|tx| {
            for id in ids(tx)? {
                let wake = tx.query_row("SELECT * FROM routine_wakes WHERE id=?", [id], load)?;
                follow(tx, &watch, &wake)?;
            }
            Ok(())
        })
    }
}

fn card(c: &Ctx, id: &str) -> Result<RoutineCard> {
    let watch = c.k.ext::<RoutineWatch>().ok_or_else(|| Error::not_found("card", id))?;
    let ws = c.workspace()?;
    c.read(|db| {
        // An agent's wait, or a person's, which has no work waiting with it.
        let (routine_id, occurrence_id, wait_id) = db
            .query_row(
                "SELECT routine_id, occurrence_id, wait_id FROM routine_wakes WHERE id=?1 AND workspace_id=?2
                 UNION ALL
                 SELECT routine_id, occurrence_id, NULL FROM routine_follows WHERE id=?1 AND workspace_id=?2",
                [id, ws],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| Error::not_found("card", id))?;
        let info = (watch.routine)(db, ws, &routine_id)?;
        let mut said = None;
        let status = match &occurrence_id {
            Some(o) => match (watch.occurrence)(db, ws, &routine_id, o)? {
                None => RoutineCardStatus::Closed,
                Some(o) => {
                    said = o.said;
                    match o.state {
                        OccurrenceState::Running => RoutineCardStatus::Running,
                        OccurrenceState::Held => RoutineCardStatus::Held,
                        OccurrenceState::Done => RoutineCardStatus::Done,
                        OccurrenceState::Failed => RoutineCardStatus::Failed,
                        OccurrenceState::Stopped => RoutineCardStatus::Stopped,
                    }
                }
            },
            None => {
                let coming = match &wait_id {
                    Some(wait) => open(db, wait)?,
                    None => info.as_ref().is_some_and(|i| !i.over),
                };
                if coming { RoutineCardStatus::Waiting } else { RoutineCardStatus::Closed }
            }
        };
        let waiting = status == RoutineCardStatus::Waiting;
        Ok(RoutineCard {
            routine_id,
            status,
            said,
            paused: waiting && info.as_ref().is_some_and(|i| i.paused),
            next_at: info.as_ref().filter(|_| waiting).and_then(|i| i.next_at),
            title: info.map(|i| i.title).unwrap_or_default(),
        })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.subscribe("agents.routines", &["routines", "workflow_runs"], Follow);
    s.ops.add(
        Op::read("runs.routine_card", "Look at a routine a chat waits for").ui_only(),
        |c: Ctx, i: ById| async move { card(&c, &i.id) },
    );
}
