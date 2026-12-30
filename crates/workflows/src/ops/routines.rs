//! Routines: list, save, switch, run and look back.

use super::runs::{RunWait, waits};
use crate::engine::store::Run;
use crate::hands::{self, same};
use crate::machines::{RoutineEvent, RoutineMachine, RoutineState};
use crate::routines::{
    self, Log, LogOutcome, Routine, RoutineAction, RoutineBody, RoutineSave, ai, deadline, week,
};
use crate::schedule::Schedule;
use chausar_kernel::check_in::{RoutineThreads, ValidateRoutineDestination};
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::{ById, Ctx, DAY, Effect, Empty, Facts, Ms, Op, Result, Setup, base};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineRow {
    /// Send back as `expected` to avoid acting on another editor's changes.
    pub revision: String,
    #[serde(flatten)]
    pub routine: Routine,
    pub last: Option<Log>,
    /// The run going on now, and what it waits for.
    pub run_id: Option<String>,
    /// Revision of the open run, when recorded. It can differ from the saved routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_revision: Option<String>,
    /// A workflow it started that needs a person. Its question belongs to that run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attention_run_id: Option<String>,
    pub waits: Vec<RunWait>,
    /// When it runs, what it looks at first and what it does, in full, a line each: what switching
    /// it on says yes to.
    pub reads: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineHistoryQuery {
    pub id: String,
    /// 90 unless set.
    #[serde(default)]
    pub days: Option<u32>,
    #[serde(default)]
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutinePreview {
    #[serde(flatten)]
    pub schedule: Schedule,
    /// When editing, keep the next time of an unchanged schedule.
    #[serde(default)]
    pub routine_id: Option<String>,
    #[serde(default)]
    pub ends_at: Option<Ms>,
    /// Whole date markers to preview for the first occurrence. No check is run.
    #[serde(default)]
    pub date_markers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SchedulePreview {
    pub words: String,
    /// The next few times.
    pub next: Vec<Ms>,
    pub timezone: String,
    /// Dates for the first occurrence, in the order requested.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dates: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineChange {
    pub id: String,
    /// Revision from routines.list or routines.get.
    #[serde(default)]
    pub expected: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineRunNow {
    pub id: String,
    #[serde(default)]
    pub expected: Option<String>,
    /// Same key, same run for this caller and routine, even after a restart.
    #[serde(default)]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineSwitchOn {
    #[serde(default)]
    pub expected: Option<String>,
    pub id: String,
    /// The `hash` of the routine you looked at. Refused when it has changed since, so a yes is only
    /// ever for what was seen. The owner may leave it out.
    #[serde(default)]
    pub hash: Option<String>,
    /// Sent by the routine's own screen once the owner read all it does there (`reads`): then even
    /// what a playbook wrote becomes theirs. Counts only with the `hash` of what was read, for the
    /// owner themselves, under no other yes.
    #[serde(default)]
    pub read: bool,
}

fn explain_log(threads: &RoutineThreads, db: &Connection, ws: &str, log: &mut Log) -> Result<()> {
    log.locate(threads, db, ws)?;
    let Some(id) = log.run_id.as_deref() else { return Ok(()) };
    if let Some(notice) = (threads.private_input)(db, ws, id)? {
        log.recovery = Some(match log.recovery.take() {
            Some(recovery) if !recovery.is_empty() => format!("{recovery}\n{notice}"),
            _ => notice.into(),
        });
    }
    Ok(())
}

fn rows(ctx: &Ctx, only: Option<&str>) -> Result<Vec<RoutineRow>> {
    let ws = ctx.workspace()?.to_string();
    let threads = ctx.k.ext::<RoutineThreads>();
    ctx.read(|c| {
        let all = match only {
            Some(id) => vec![routines::get(c, &ws, id)?],
            None => routines::list(c, &ws, false)?,
        };
        let mut work = super::agent_waits::AgentWork::new(ctx, c);
        all.into_iter()
            .map(|r| {
                let mut last = routines::history(c, &r.id, 0, 1)?.pop();
                if let Some((threads, log)) = threads.as_deref().zip(last.as_mut()) {
                    explain_log(threads, c, &ws, log)?;
                }
                let active = routines::active(c, &ws, &r.id, true)?;
                let run_revision = active.as_ref().and_then(|a| a.start.as_ref()?.revision.clone());
                let run_id = active.map(|a| a.id);
                let attention_run_id = match run_id.as_deref() {
                    Some(root) => c
                        .query_row(
                            "SELECT w.id FROM workflow_runs w JOIN workflow_steps s ON s.run_id=w.id
                         WHERE w.workspace_id=?1 AND s.workspace_id=?1 AND w.root_run_id=?2 AND w.id<>?2
                           AND w.state IN ('running','waiting') AND s.state='waiting'
                           AND (s.wait_kind IN ('person','approval','connection','receipt','check')
                                OR json_extract(s.wait,'$.asks') IS NOT NULL)
                         ORDER BY s.rowid LIMIT 1",
                            [&ws, root],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()?,
                    None => None,
                };
                let waits = attention_run_id
                    .as_ref()
                    .or(run_id.as_ref())
                    .map(|id| waits(c, id, &mut work))
                    .transpose()?
                    .unwrap_or_default();
                let reads = routines::mcp_events::lines(ctx, c, &r.body);
                Ok(RoutineRow {
                    revision: r.revision()?,
                    routine: r,
                    last,
                    run_id,
                    run_revision,
                    attention_run_id,
                    waits,
                    reads,
                })
            })
            .collect()
    })
}

// An agent can change a schedule directly or through a workflow it helped shape.
fn agent_work(ctx: &Ctx) -> bool {
    ctx.actor.agent_id().is_some() || ctx.actor.reach().is_some_and(|r| !r.agents.is_empty())
}

// A script approval covers its inputs, not future access to the report chat.
// Check under the writer lock both for resume and for saves that go live.
fn check_destination(ctx: &Ctx, tx: &chausar_kernel::Tx, ws: &str, action: &RoutineAction) -> Result<()> {
    let RoutineAction::Agent { conversation_id: Some(chat), agent_id, .. } = action else {
        return Ok(());
    };
    let unavailable = || {
        chausar_kernel::Error::conflict("The report conversation is unavailable.")
            .recovery("Edit the routine and choose where it should report.")
    };
    let check = ctx.k.ext::<ValidateRoutineDestination>().ok_or_else(unavailable)?;
    (check.0)(tx, ws, chat, agent_id.as_deref()).map_err(|e| match e.code {
        chausar_kernel::Code::Internal | chausar_kernel::Code::NotAllowedNow => e,
        _ => unavailable(),
    })
}

async fn save(ctx: Ctx, mut i: RoutineSave) -> Result<Routine> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|db| ai::authorise(&ctx, db, &i))?;
    if let Some(id) = &i.id {
        let old = ctx.read(|db| routines::get(db, &ws, id))?;
        old.check_revision(i.expected.as_deref())?;
        // Keep the decision and the authors tied to this version through validation
        // and the final write, even for callers that omitted the optional revision.
        i.expected = Some(old.revision()?);
        if old.state == RoutineState::Paused {
            i.paused = true;
        } else if i.paused && agent_work(&ctx) && ctx.approval().is_none() {
            // A draft may have been switched on since the policy check.
            return Err(routines::changed());
        }
    }
    let hands = routines::hands_after(&ctx, &i).await?;
    routines::check(&ctx, &i, &hands).await?;
    ctx.write(|tx| {
        ai::authorise(&ctx, tx, &i)?;
        ai::validate(&ctx, tx, &i.body)?;
        if !i.paused {
            check_destination(&ctx, tx, &ws, &i.body.action)?;
        }
        routines::save(tx, &ws, i, &hands)
    })
}
/// What saving it allows. Switched on, it is a standing rule.
async fn save_facts(ctx: Ctx, v: Value) -> Facts {
    let editing = v["id"].is_string();
    let paused = editing && find(&ctx, &v).await.is_ok_and(|old| old.state == RoutineState::Paused);
    // Replacing a running routine with a draft also switches it off. An agent
    // cannot use the permission to prepare drafts to make that decision.
    let replaces = editing && !paused && agent_work(&ctx);
    let title = v["title"].as_str().unwrap_or("a routine").trim();
    let off = v["paused"] == json!(true);
    let body = serde_json::from_value::<RoutineBody>(v.clone()).ok();
    let what = body.as_ref().map_or("What it does cannot be read.".into(), RoutineBody::words);
    let on = if off || paused { "switched off" } else { "and let it run by itself" };
    Facts {
        effect: (!off || replaces).then_some(Effect::Admin),
        summary: Some(format!("Save the routine \"{title}\" {on}. {what}")),
        content: body.and_then(|b| b.hash().ok()),
        ..Default::default()
    }
}
pub(super) async fn find(ctx: &Ctx, v: &Value) -> Result<Routine> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|c| routines::get(c, &ws, v["id"].as_str().unwrap_or_default()))
}

fn live(r: &Routine) -> bool {
    matches!(r.state, RoutineState::Active | RoutineState::Failing)
}

fn stop(op: Op, event: RoutineEvent) -> Op {
    op.idempotent()
        .facts_in(|ctx, v| async move {
            let r = find(&ctx, &v).await.ok();
            Facts {
                effect: (agent_work(&ctx) && r.as_ref().is_none_or(live)).then_some(Effect::Admin),
                content: r.map(|r| r.hash),
                ..Default::default()
            }
        })
        .ready(|ctx, v| async move { find(&ctx, &v).await?.check_revision(v["expected"].as_str()) })
        .shows_or(move |ctx, v| async move { Ok(super::yes::stop(&find(&ctx, &v).await?, event)) })
}

async fn resume_facts(ctx: Ctx, v: Value) -> Facts {
    let found = find(&ctx, &v).await.ok();
    let summary = match &found {
        Some(r) => format!("Let the routine \"{}\" run by itself. {}", r.title, r.body.words()),
        None => "Switch on a routine that cannot be found".into(),
    };
    Facts { summary: Some(summary), content: found.map(|r| r.hash), ..Default::default() }
}
fn switch(
    ctx: &Ctx,
    id: &str,
    e: RoutineEvent,
    seen: Option<&str>,
    read: bool,
    expected: Option<&str>,
) -> Result<Routine> {
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        let r = routines::get(tx, &ws, id)?;
        r.check_revision(expected)?;
        // The owner may have activated a draft between the policy check and this write.
        if matches!(e, RoutineEvent::Pause | RoutineEvent::Remove)
            && live(&r)
            && agent_work(ctx)
            && ctx.approval().is_none()
        {
            return Err(routines::changed());
        }
        if e == RoutineEvent::Resume {
            same(&ctx.actor, seen, &r.hash)?;
            deadline::check_start(&r, tx.now)?;
        } else if deadline::expire(tx, &r)? {
            let finished = routines::get(tx, &ws, id)?;
            if e == RoutineEvent::Remove {
                return routines::switch(tx, &finished, e);
            }
            return Ok(finished);
        }
        // Being there already is what was asked for.
        let there = matches!(
            (e, r.state),
            (RoutineEvent::Pause, RoutineState::Paused)
                | (RoutineEvent::Resume, RoutineState::Active | RoutineState::Failing)
                | (RoutineEvent::Remove, RoutineState::Removed)
        );
        if e == RoutineEvent::Resume && !there {
            if r.body.event_watch().is_some()
                && (!read || seen != Some(r.hash.as_str()) || !hands::is_owner(&ctx.actor))
            {
                return Err(chausar_kernel::Error::new(
                    chausar_kernel::Code::Denied,
                    "Review this MCP event routine before switching it on.",
                ));
            }
            routines::script::refuse_unread(&r, read, seen)?;
            check_destination(ctx, tx, &ws, &r.body.action)?;
            routines::script::ready(&ctx.k, tx, &r)?;
            ai::validate(ctx, tx, &r.body)?;
        }
        if e == RoutineEvent::Resume && !there && hands::agreed(ctx) {
            let left = hands::after_yes(&r.hands, read);
            tx.execute(
                "UPDATE routines SET hands=? WHERE id=?",
                chausar_kernel::rusqlite::params![serde_json::to_string(&left)?, &r.id],
            )?;
        }
        if there {
            return Ok(r);
        }
        let r = routines::switch(tx, &r, e)?;
        if e == RoutineEvent::Resume {
            routines::mcp_events::activate(&ctx.k, tx, &r)?;
        }
        Ok(r)
    })
}
fn preview(ctx: &Ctx, request: RoutinePreview) -> Result<SchedulePreview> {
    let s = request.schedule;
    let ws = ctx.workspace()?.to_string();
    let now = ctx.k.now();
    let tz = ctx.read(|c| Ok(base::workspace(c, &ws)?.timezone))?;
    s.check(&tz, now)?;
    let mut next = vec![];
    if let (anchor, Some(first)) =
        routines::dates::upcoming(ctx, request.routine_id.as_deref(), &s, &tz, now)?
    {
        next.push(first);
        let mut t = first;
        while next.len() < 5 {
            let Some(n) = s.next(&tz, anchor, t)? else { break };
            next.push(n);
            t = n;
        }
    }
    if let Some(end) = request.ends_at {
        next.retain(|&at| at < end);
    }
    let zone = s.zone(&tz)?;
    let mut dates = vec![];
    if let Some(&at) = next.first() {
        let day = crate::schedule::at(at, zone)?.date_naive();
        for marker in request.date_markers {
            dates.push(routines::dates::date(day, &marker)?);
        }
    }
    Ok(SchedulePreview { words: s.words(), next, timezone: zone.name().into(), dates })
}

pub fn register(s: &mut Setup) {
    s.machine::<RoutineMachine>();
    let o = &mut s.ops;
    o.add(
        Op::write("routines.save", "Save a routine")
            .describe("Something to do again and again, or once later: a schedule (cron, crons for up to eight independent expressions, every or at, in the owner's time zone), an optional check in plain code that looks first, and one thing to do: ask an agent, run a workflow or call an operation. Use `quiet` when the owner only wants to hear about something new. Set ends_at (Unix milliseconds) only for recurring schedules. Scheduled agents can report complete=true to finish early. Only the owner can extend or remove a deadline. With `paused` it waits for the owner to switch it on.")
            .facts_in(save_facts)
            .ready(|c, v| async move {
                let i: RoutineSave = chausar_kernel::op::parse(v)?;
                c.read(|db| {
                    ai::authorise(&c, db, &i)?;
                    if let Some(id) = &i.id {
                        routines::get(db, c.workspace()?, id)?.check_revision(i.expected.as_deref())?;
                    }
                    Ok(())
                })
            })
            .shows_or(super::yes::save),
        save,
    );
    o.add(Op::read("routines.list", "List routines"), |c: Ctx, _: Empty| async move { rows(&c, None) });
    o.add(Op::read("routines.get", "Open a routine"), |c: Ctx, i: ById| async move {
        Ok(rows(&c, Some(&i.id))?.remove(0))
    });
    o.add(
        Op::write("routines.run_now", "Run a routine now")
            .describe("Does it once, whatever its check says. Its next time stays the same.")
            .facts_in(|c, v| async move {
                let found = find(&c, &v).await.ok();
                let summary = match &found {
                    Some(r) => format!("Run the routine \"{}\" once now. {}", r.title, r.body.words()),
                    None => "Run a routine that cannot be found".into(),
                };
                Facts {
                    effect: Some(Effect::Act),
                    summary: Some(summary),
                    content: found.map(|r| r.hash),
                    ..Default::default()
                }
            })
            .shows_or(super::yes::run_now)
            .ready(|c, _| async move { c.read(|db| super::runs::may_start(&c, db)) }),
        |c: Ctx, i: RoutineRunNow| async move {
            let ws = c.workspace()?.to_string();
            let r = c.read(|db| {
                super::runs::may_start(&c, db)?;
                routines::get(db, &ws, &i.id)
            })?;
            routines::run_now(&c, r, i.expected.as_deref(), i.key.as_deref()).await as Result<Run>
        },
    );
    o.add(
        Op::new(Effect::Act, "routines.test", "Test in a separate conversation").ui_only(),
        |c: Ctx, i: RoutineRunNow| async move {
            deadline::owner(&c)?;
            let r = c.read(|db| routines::get(db, c.workspace()?, &i.id))?;
            routines::request_run(&c, r, i.expected.as_deref(), i.key.as_deref(), true).await
        },
    );
    o.add(
        Op::write("routines.finish", "Finish a repeating routine early").ui_only().idempotent(),
        |c: Ctx, i: RoutineChange| async move {
            deadline::owner(&c)?;
            c.write(|tx| {
                let r = routines::get(tx, c.workspace()?, &i.id)?;
                r.check_revision(i.expected.as_deref())?;
                deadline::finish(
                    tx,
                    &r,
                    routines::Provenance {
                        ends_at: r.body.ends_at,
                        ..routines::Provenance::requested(&c.actor)
                    },
                )
            })
        },
    );
    for (op, event) in [
        (Op::write("routines.pause", "Pause a routine"), RoutineEvent::Pause),
        (
            Op::write("routines.remove", "Remove a routine")
                .describe("It stops and leaves the list. Its history is kept."),
            RoutineEvent::Remove,
        ),
    ] {
        o.add(stop(op, event), move |c: Ctx, i: RoutineChange| async move {
            switch(&c, &i.id, event, None, false, i.expected.as_deref())
        });
    }
    o.add(
        Op::new(Effect::Admin, "routines.resume", "Switch a routine on")
            .describe("It runs by itself from then on. Send back the `hash` of the routine as you saw it.")
            .idempotent()
            .facts_in(resume_facts)
            .shows_or(super::yes::resume)
            .ready(|c, v| async move {
                let r = find(&c, &v).await?;
                r.check_revision(v["expected"].as_str())?;
                if r.body.event_watch().is_some() || r.body.script().is_some() {
                    deadline::owner(&c)?;
                }
                same(&c.actor, v["hash"].as_str(), &r.hash)
            }),
        |c: Ctx, i: RoutineSwitchOn| async move {
            let read = hands::read_it(&c, i.read && i.hash.is_some());
            let r = c.read(|db| routines::get(db, c.workspace()?, &i.id))?;
            routines::script::check_resume(&c, &r).await?;
            switch(&c, &i.id, RoutineEvent::Resume, i.hash.as_deref(), read, i.expected.as_deref())
        },
    );
    o.add(
        Op::read("routines.history", "Look back at a routine")
            .describe("Every time it came round, newest first, including the times there was nothing to do."),
        |c: Ctx, i: RoutineHistoryQuery| async move {
            let ws = c.workspace()?.to_string();
            let from = c.k.now() - Ms::from(i.days.unwrap_or(90)) * DAY;
            c.read(|db| {
                let r = routines::get(db, &ws, &i.id)?;
                let mut logs = routines::history(db, &r.id, from, i.limit.unwrap_or(200).clamp(1, 2000))?;
                if let Some(threads) = c.k.ext::<RoutineThreads>() {
                    for log in &mut logs {
                        explain_log(&threads, db, &ws, log)?;
                    }
                }
                Ok(logs)
            }) as Result<Vec<Log>>
        },
    );
    o.add(Op::read("routines.week", "Show what runs by itself on a calendar").describe("Routines and scheduled workflows between `from` and `from` plus `days`, past ones with what happened."), |c: Ctx, mut i: week::WeekQuery| async move {
        if !hands::is_owner(&c.actor) {
            i.device_timezone_change = None;
        }
        let ws = c.workspace()?.to_string();
        let now = c.k.now();
        c.read(|db| week::week(db, &ws, &i, now))
    });
    o.add(
        Op::read("routines.schedule_preview", "Read a schedule back")
            .describe("A schedule in words, with its next five times."),
        |c: Ctx, i: RoutinePreview| async move { preview(&c, i) },
    );
    routines::timezone::register(s);
    routines::page::register(s);
    routines::script::register(s);
    s.ops.export::<LogOutcome>();
}
