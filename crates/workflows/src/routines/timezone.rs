//! Review and move only future wall-clock schedules in one workspace.

use super::{Routine, last_scheduled, line_up, list, next_time};
use crate::def::{Definition, TriggerConfig};
use crate::library::{self, Workflow};
use crate::machines::{RoutineState, WorkflowState};
use crate::schedule::{self, Schedule};
use crate::trigger::{self, Trigger};
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ctx, Effect, Error, Ms, Op, Result, Setup, Tx, base};
use chrono_tz::Tz;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeviceTimezoneChange {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TimezoneReview {
    pub revision: String,
    pub schedules: Vec<ClockSchedule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClockSchedule {
    pub id: String,
    pub title: String,
    pub before: Ms,
    pub after: Ms,
}
#[derive(Deserialize, JsonSchema)]
struct MoveTimezone {
    change: DeviceTimezoneChange,
    revision: String,
}

enum Target {
    Routine,
    Workflow { id: String, node: String },
}

struct Move {
    shown: ClockSchedule,
    revision: String,
    target: Target,
}

pub(super) struct Review<'a> {
    db: &'a Connection,
    workspace: &'a str,
    timezone: &'a str,
    from: Tz,
    to: Tz,
    now: Ms,
    moves: Vec<Move>,
}

impl<'a> Review<'a> {
    pub(super) fn new(
        db: &'a Connection,
        workspace: &'a str,
        timezone: &'a str,
        change: &DeviceTimezoneChange,
        now: Ms,
    ) -> Result<Self> {
        let from = schedule::zone(&change.from)?;
        let to = schedule::zone(&change.to)?;
        Ok(Self { db, workspace, timezone, from, to, now, moves: vec![] })
    }

    fn schedule(&self, schedule: &Schedule) -> Result<Option<Schedule>> {
        schedule.move_clock(self.timezone, self.from, self.to)
    }

    pub(super) fn routine(&mut self, routine: &Routine) -> Result<()> {
        // A due tick owns catch-up. Event watches need their ordinary review.
        let Some(before) = routine.next_at.filter(|&at| at > self.now) else { return Ok(()) };
        if !matches!(routine.state, RoutineState::Active | RoutineState::Failing)
            || routine.body.event_watch().is_some()
        {
            return Ok(());
        }
        let Some(schedule) = self.schedule(&routine.body.schedule)? else { return Ok(()) };
        let last = last_scheduled(self.db, &routine.id)?;
        let after = schedule::after_move(self.now, last, self.from, self.to)?;
        // Keep the normal backoff relative to the current time, and never repeat a handled slot.
        let mut proposed = routine.clone();
        proposed.body.schedule = schedule;
        let next = next_time(&proposed, self.timezone, routine.failures, self.now)?;
        let next = match next {
            Some(at) if at <= after => proposed.body.schedule.next(self.timezone, routine.anchor, after)?,
            other => other,
        };
        let Some(after) = next.filter(|&at| routine.body.ends_at.is_none_or(|end| at < end)) else {
            return Ok(());
        };
        self.moves.push(Move {
            shown: ClockSchedule { id: routine.id.clone(), title: routine.title.clone(), before, after },
            revision: routine.revision()?,
            target: Target::Routine,
        });
        Ok(())
    }

    pub(super) fn workflow(&mut self, workflow: &Workflow, trigger: &Trigger) -> Result<()> {
        let Some(before) = trigger.next_at.filter(|&at| at > self.now) else { return Ok(()) };
        if workflow.state != WorkflowState::Live || !trigger.enabled {
            return Ok(());
        }
        let TriggerConfig::Schedule { schedule, .. } = &trigger.config else { return Ok(()) };
        let Some(schedule) = self.schedule(schedule)? else { return Ok(()) };
        let last = self.db.query_row(
            "SELECT max(cast(substr(key,4) AS INTEGER)) FROM workflow_fires
             WHERE trigger_id=? AND key GLOB 'at:[0-9]*'",
            [&trigger.id],
            |row| row.get(0),
        )?;
        let after = schedule::after_move(self.now, last, self.from, self.to)?;
        let Some(after) = schedule.next(self.timezone, trigger.anchor, after)? else { return Ok(()) };
        self.moves.push(Move {
            shown: ClockSchedule { id: trigger.id.clone(), title: workflow.title.clone(), before, after },
            revision: workflow.revision.to_string(),
            target: Target::Workflow { id: workflow.id.clone(), node: trigger.node_id.clone() },
        });
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<TimezoneReview> {
        self.sort();
        self.shown()
    }

    fn sort(&mut self) {
        self.moves.sort_by(|a, b| a.shown.id.cmp(&b.shown.id));
    }

    fn shown(&self) -> Result<TimezoneReview> {
        let revisions: Vec<_> = self.moves.iter().map(|m| (&m.shown, &m.revision)).collect();
        let bytes = serde_json::to_vec(&(
            self.workspace,
            self.timezone,
            self.from.name(),
            self.to.name(),
            revisions,
        ))?;
        Ok(TimezoneReview {
            revision: hex::encode(Sha256::digest(bytes)),
            schedules: self.moves.iter().map(|m| m.shown.clone()).collect(),
        })
    }
}

fn changed() -> Error {
    Error::conflict("The schedules changed while you were reviewing them.")
        .recovery("Review the latest times before moving the schedules.")
}

fn apply(tx: &Tx, ws: &str, input: MoveTimezone) -> Result<usize> {
    let timezone = base::workspace(tx, ws)?.timezone;
    let mut review = Review::new(tx, ws, &timezone, &input.change, tx.now)?;
    for r in list(tx, ws, false)? {
        review.routine(&r)?;
    }
    for w in library::list(tx, ws, false)? {
        for t in trigger::of_workflow(tx, &w.id)? {
            review.workflow(&w, &t)?;
        }
    }
    review.sort();
    if review.moves.is_empty() || input.revision != review.shown()?.revision {
        return Err(changed());
    }
    let mut workflows = BTreeMap::<String, (Workflow, Definition)>::new();
    let moved = review.moves.len();
    for item in review.moves {
        let id = &item.shown.id;
        let zone = review.to.name();
        match item.target {
            Target::Routine => {
                let mut r = super::get(tx, ws, id)?;
                r.body.schedule.timezone = Some(zone.into());
                tx.execute(
                    "UPDATE routines SET body=?, updated_at=? WHERE workspace_id=? AND id=?",
                    params![serde_json::to_string(&r.body)?, tx.now, ws, id],
                )?;
                line_up(tx, id, Some(item.shown.after))?;
                tx.emit(NewEvent::new(ws, "routines", "updated", id, json!({})))?;
            }
            Target::Workflow { id: workflow_id, node } => {
                let (_, def) = match workflows.entry(workflow_id) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let w = library::get(tx, ws, entry.key())?;
                        let live = w.live_version.ok_or_else(changed)?;
                        let def = library::definition(tx, &w.id, live)?;
                        entry.insert((w, def))
                    }
                };
                let schedule = def
                    .nodes
                    .iter_mut()
                    .find(|n| n.id == node)
                    .and_then(|n| n.config.get_mut("schedule"))
                    .and_then(Value::as_object_mut)
                    .ok_or_else(changed)?;
                schedule.insert("timezone".into(), json!(zone));
                trigger::move_clock(tx, ws, id, zone, item.shown.after)?;
            }
        }
    }
    for (_, (w, def)) in workflows {
        library::move_schedule_version(tx, &w, &def)?;
    }
    Ok(moved)
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "routines.move_timezone", "Move reviewed schedules to another time zone")
            .ui_only(),
        |ctx: Ctx, input: MoveTimezone| async move {
            let ws = ctx.workspace()?.to_string();
            ctx.write(|tx| apply(tx, &ws, input))
        },
    );
}
