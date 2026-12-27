//! A routine's time has come: look, then do it or let it be.

use super::{
    LogOutcome, OnlyIf, Routine, RoutineAction, RoutineBody, RoutineCheck, get_row, line_up, local, next_time,
};
use crate::compare;
use crate::def::{Definition, Edge, Kind, Node};
use crate::engine::start::{self, NewRun};
use crate::engine::store::{self, Cause, Mode, Options, Run, Source};
use crate::hands::{self, Hands, Part};
use crate::machines::{RoutineEvent, RoutineMachine, RoutineState, RunState};
use crate::trigger::due;
use chausar_kernel::event::NewEvent;
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{ById, Code, Ctx, Error, Kernel, Ms, Result, Setup, Tx, base, enum_str};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// What an agent says when there is nothing to report.
const NOTHING: &str = "Nothing new";

/// The work as a workflow: a start, one step and nothing else.
pub fn definition(b: &RoutineBody) -> Definition {
    let (kind, config) = match &b.action {
        RoutineAction::Agent { prompt, agent_id, conversation_id } => {
            let said = format!(
                "{prompt}\n\nThis runs by itself on a schedule; nobody is waiting at the screen. If there is nothing the owner needs to know, answer with only: {NOTHING}."
            );
            let context = if b.check.is_some() { json!("{{ trigger.check }}") } else { Value::Null };
            (
                Kind::Agent,
                json!({"prompt": said, "agent_id": agent_id, "conversation_id": conversation_id, "context": context}),
            )
        }
        RoutineAction::Workflow { workflow_id, input } => {
            (Kind::Workflow, json!({"workflow_id": workflow_id, "input": input}))
        }
        RoutineAction::Operation { op, input } => (Kind::Tool, json!({"tool": op, "input": input})),
    };
    let node = |id: &str, kind, config: Value| Node {
        id: id.into(),
        kind,
        title: String::new(),
        config: config
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .collect(),
        position: Default::default(),
        on_error: None,
        retry: None,
        timeout_secs: None,
        join: None,
        note: None,
    };
    Definition {
        nodes: vec![node("start", Kind::Trigger, json!({"on": "manual"})), node("work", kind, config)],
        edges: vec![Edge { from: "start".into(), port: None, to: "work".into() }],
        ..Default::default()
    }
}

/// What a check saw.
struct Look {
    result: Value,
    /// A fingerprint to compare with next time.
    mark: String,
    /// Whether there is something to do.
    go: bool,
}
async fn look(k: &Kernel, r: &Routine, c: &RoutineCheck) -> Result<Look> {
    let mut result = c.look(k, r).await?;
    if let Some(path) = c.look_at.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        for part in path.split('.') {
            result = result.get_mut(part).map(Value::take).unwrap_or(Value::Null);
        }
    }
    let mark = hex::encode(Sha256::digest(result.to_string().as_bytes()));
    let go = match c.only_if {
        OnlyIf::Changed => r.seen.as_deref() != Some(mark.as_str()),
        OnlyIf::NotEmpty => match &result {
            Value::Null => false,
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => match (o.get("rows"), o.get("count").and_then(Value::as_i64)) {
                (Some(Value::Array(a)), _) => !a.is_empty(),
                (_, Some(n)) => n > 0,
                _ => !o.is_empty(),
            },
            Value::Number(n) => n.as_f64() != Some(0.0),
            Value::String(s) => !s.trim().is_empty(),
            Value::Bool(b) => *b,
        },
        OnlyIf::Matches => compare::matches(&c.filter, &result, k.now()),
    };
    Ok(Look { result, mark, go })
}

fn log(
    tx: &Tx,
    r: &Routine,
    due_at: Ms,
    outcome: LogOutcome,
    source: &str,
    run: Option<&str>,
    note: Option<String>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO routine_log(routine_id,due_at,at,outcome,source,run_id,note) VALUES(?,?,?,?,?,?,?)",
        params![r.id, due_at, tx.now, enum_str(&outcome)?, source, run, note],
    )?;
    tx.emit(NewEvent::new(
        &r.workspace_id,
        "routines",
        "ran",
        &r.id,
        json!({"outcome": outcome, "run_id": run}),
    ))?;
    Ok(())
}
fn open_run(tx: &Tx, id: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE routine_id=? AND state IN ('queued','running','waiting'))",
        [id],
        |r| r.get(0),
    )?)
}
#[allow(clippy::too_many_arguments)]
fn begin(
    tx: &Tx,
    r: &Routine,
    at: Ms,
    source: Source,
    by: &str,
    missed: usize,
    seen: Option<Look>,
    starter: Hands,
) -> Result<Run> {
    let hash = store::keep(tx, &definition(&r.body))?;
    let mut input = Map::new();
    input.insert("scheduled_for".into(), json!(local(tx, r, at)?));
    input.insert("missed".into(), json!(missed));
    if let Some(l) = seen {
        input.insert("check".into(), l.result);
        input.insert("mark".into(), json!(l.mark));
    }
    let mut hands = r.hands.clone();
    hands::join(&mut hands, starter);
    start::start(
        tx,
        NewRun {
            workspace_id: r.workspace_id.clone(),
            workflow_id: None,
            routine_id: Some(r.id.clone()),
            version: None,
            hash,
            title: r.title.clone(),
            mode: Mode::Live,
            cause: Cause { source, by: by.into(), key: Some(format!("at:{at}")) },
            trigger_node: Some("start".into()),
            input: Value::Object(input),
            options: Options::default(),
            hands,
        },
    )
}

#[derive(Deserialize)]
struct Tick {
    id: String,
    at: Ms,
}
struct TickJob;
#[async_trait::async_trait]
impl JobHandler for TickJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Tick = job.payload()?;
        let mine = |r: &Routine| {
            matches!(r.state, RoutineState::Active | RoutineState::Failing) && r.next_at == Some(p.at)
        };
        let r = match job.read(|c| get_row(c, &p.id)) {
            Ok(r) if mine(&r) => r,
            Ok(_) => return Outcome::done(),
            Err(e) if e.code == Code::NotFound => return Outcome::done(),
            Err(e) => return Err(e),
        };
        let seen = match &r.body.check {
            Some(c) => Some(look(&job.k, &r, c).await),
            None => None,
        };
        job.k.db().write_as("system:routines", |tx| {
            // Changed while we looked: whoever changed it has set a new time.
            let r = get_row(tx, &p.id)?;
            if !mine(&r) {
                return Ok(());
            }
            let tz = base::workspace(tx, &r.workspace_id)?.timezone;
            let (times, n) = r.body.schedule.between(&tz, r.anchor, p.at - 1, tx.now, 1)?;
            // One run is enough for a routine, however many times were missed.
            let policy = match r.body.catch_up {
                crate::def::CatchUp::Skip => crate::def::CatchUp::Skip,
                _ => crate::def::CatchUp::Once,
            };
            let mut failures = r.failures;
            match due(&times, n, policy, tx.now).pop() {
                None => log(
                    tx,
                    &r,
                    p.at,
                    LogOutcome::Missed,
                    "schedule",
                    None,
                    Some("Chausar was not running.".into()),
                )?,
                Some(_) if open_run(tx, &r.id)? => {
                    log(
                        tx,
                        &r,
                        p.at,
                        LogOutcome::Skipped,
                        "schedule",
                        None,
                        Some("The last one was still going.".into()),
                    )?;
                }
                Some(d) => match seen {
                    Some(Err(e)) => {
                        failures += 1;
                        log(tx, &r, d.at, LogOutcome::Failed, "schedule", None, Some(looked(&e)))?;
                        trouble(tx, &r, failures, &e)?;
                    }
                    Some(Ok(l)) if !l.go => log(tx, &r, d.at, LogOutcome::Quiet, "schedule", None, None)?,
                    other => {
                        let l = other.transpose()?;
                        let run =
                            begin(tx, &r, d.at, Source::Schedule, "system:routines", d.missed, l, vec![])?;
                        let note = (d.missed > 0)
                            .then(|| "Made up for a time when Chausar was not running.".to_string());
                        log(tx, &r, d.at, LogOutcome::Started, "schedule", Some(&run.id), note)?;
                    }
                },
            }
            let next = next_time(&r, &tz, failures, tx.now)?;
            line_up(tx, &r.id, next)?;
            if next.is_none() {
                tx.advance::<RoutineMachine>(&r.id, RoutineEvent::Finish, None)?;
            }
            Ok(())
        })?;
        Outcome::done()
    }
}

/// Do it now, whatever the check says.
pub async fn run_now(ctx: &Ctx, r: Routine) -> Result<Run> {
    let seen = match &r.body.check {
        Some(c) => match look(&ctx.k, &r, c).await {
            Ok(x) => Some(x),
            // Said where the owner looks back, as when it comes round by itself.
            Err(e) => {
                let e = Error { message: looked(&e), ..e };
                ctx.write(|tx| {
                    log(tx, &r, tx.now, LogOutcome::Failed, "manual", None, Some(e.message.clone()))
                })?;
                return Err(e);
            }
        },
        None => None,
    };
    let starter = hands::caller(ctx, Part::Started).await;
    ctx.write(|tx| {
        // What was looked at and judged is what runs.
        let now = get_row(tx, &r.id)?;
        if now.revision()? != r.revision()? {
            return Err(
                Error::conflict("It was changed just now.").recovery("Look at it, then run it again.")
            );
        }
        if open_run(tx, &r.id)? {
            return Err(Error::conflict("It is already running.")
                .recovery("Wait for it to finish, or stop it first."));
        }
        let run = begin(tx, &now, tx.now, Source::Manual, tx.actor(), 0, seen, starter)?;
        log(tx, &r, tx.now, LogOutcome::Started, "manual", Some(&run.id), None)?;
        Ok(run)
    })
}

/// What went wrong with the look first, so that it is not taken for the work itself.
fn looked(e: &Error) -> String {
    format!("Looking first did not work. {}", e.message)
}
/// The first failure in a row tells the owner; the ones after it do not.
fn trouble(tx: &Tx, r: &Routine, failures: u32, e: &Error) -> Result<()> {
    tx.execute("UPDATE routines SET failures=? WHERE id=?", params![failures, r.id])?;
    if r.state == RoutineState::Active {
        tx.advance::<RoutineMachine>(&r.id, RoutineEvent::Trouble, Some(&e.message))?;
        tx.emit(NewEvent::new(
            &r.workspace_id,
            "routines",
            "trouble",
            &r.id,
            json!({"title": r.title, "because": e.message, "recovery": e.recovery}),
        ))?;
    }
    Ok(())
}
/// A run of a routine came to an end.
pub fn ended(tx: &Tx, run_id: &str) -> Result<()> {
    let run = store::run(tx, run_id)?;
    let Some(id) = &run.routine_id else { return Ok(()) };
    let r = get_row(tx, id)?;
    let said = run.output.as_ref().and_then(|o| o.get("text")).and_then(Value::as_str);
    let nothing = said.is_some_and(|s| s.trim().trim_end_matches('.').eq_ignore_ascii_case(NOTHING));
    let (outcome, note) = match run.state {
        RunState::Done if nothing => (LogOutcome::NothingNew, None),
        RunState::Done => (LogOutcome::Done, said.map(crate::engine::perform::brief)),
        RunState::Failed => (LogOutcome::Failed, run.error.as_ref().map(|e| e.error.message.clone())),
        RunState::Cancelled => (LogOutcome::Stopped, None),
        _ => return Ok(()), // continued meanwhile
    };
    // The same end may be reported twice; only the first counts.
    let new = tx.execute(
        "UPDATE routine_log SET outcome=?1, note=coalesce(?2, note) WHERE run_id=?3 AND outcome<>?1",
        params![enum_str(&outcome)?, note, run.id],
    )?;
    if new == 0 {
        return Ok(());
    }
    let alive = matches!(r.state, RoutineState::Active | RoutineState::Failing);
    match run.state {
        RunState::Done => {
            let mark = run.input.get("mark").and_then(Value::as_str);
            tx.execute(
                "UPDATE routines SET failures=0, seen=coalesce(?, seen) WHERE id=?",
                params![mark, r.id],
            )?;
            if r.state == RoutineState::Failing {
                tx.advance::<RoutineMachine>(&r.id, RoutineEvent::Recover, None)?;
                let tz = base::workspace(tx, &r.workspace_id)?.timezone;
                line_up(tx, &r.id, next_time(&r, &tz, 0, tx.now)?)?;
            }
            let quiet = nothing || r.body.quiet;
            tx.emit(NewEvent::new(
                &r.workspace_id,
                "routines",
                "finished",
                &r.id,
                json!({"title": r.title, "run_id": run.id, "nothing_new": nothing, "quiet": quiet}),
            ))?;
        }
        RunState::Failed if alive => {
            let e = run.error.map_or_else(|| Error::internal("no reason kept"), |e| e.error);
            let failures = r.failures + 1;
            trouble(tx, &r, failures, &e)?;
            let tz = base::workspace(tx, &r.workspace_id)?.timezone;
            // Never sooner than already planned.
            if let (Some(later), Some(now)) = (next_time(&r, &tz, failures, tx.now)?, r.next_at)
                && later > now
            {
                line_up(tx, &r.id, Some(later))?;
            }
        }
        _ => {}
    }
    Ok(())
}
struct EndedJob;
#[async_trait::async_trait]
impl JobHandler for EndedJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<ById>()?.id;
        job.k.db().write_as("system:routines", |tx| ended(tx, &id))?;
        Outcome::done()
    }
}
pub fn register(s: &mut Setup) {
    s.job("routines.tick", TickJob);
    s.job("routines.ended", EndedJob);
}
