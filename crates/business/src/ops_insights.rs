//! `insights.*` and `briefings.*` operations, the daily job and the event listeners that keep
//! detectors current.

use crate::briefings::{self, Briefing};
use crate::insights::{self, Finding, Insight, Scan};
use crate::money::docs;
use crate::util;
use chausar_kernel::{
    Ctx, Event, JobCtx, JobHandler, Kernel, NewJob, Op, Outcome, Result, Setup, Subscriber,
};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListInput {
    /// `open acting done dismissed stale`; open and acting when left out.
    #[serde(default)]
    pub states: Vec<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Dismiss {
    pub id: String,
    #[serde(default)]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Id {
    pub id: String,
}

pub const DAILY: &str = "business.daily";
pub const SCAN: &str = "business.scan";

pub fn register(s: &mut Setup) {
    s.machine::<insights::InsightMachine>();
    let o = &mut s.ops;
    o.add(
        Op::read("insights.list", "Things worth your attention")
            .facts_in(crate::says::of("insights.list"))
            .describe("Open insights, most serious first, each with its evidence ids and a suggested step."),
        |c: Ctx, i: ListInput| async move {
            let ws = c.workspace()?.to_string();
            let out: Vec<Insight> = c.read(|db| insights::list(db, &ws, &i.states, i.limit.unwrap_or(50)))?;
            Ok(out)
        },
    );
    o.add(
        Op::write("insights.dismiss", "Dismiss an insight")
            .facts_in(crate::says::of("insights.dismiss"))
            .describe("It will not come back unless the situation changes."),
        |c: Ctx, i: Dismiss| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| insights::dismiss(tx, &ws, &i.id, i.reason.as_deref()))
        },
    );
    o.add(
        Op::write("insights.resolve", "Mark an insight handled")
            .facts_in(crate::says::of("insights.resolve")),
        |c: Ctx, i: Id| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| insights::resolve(tx, &ws, &i.id))
        },
    );
    o.add(
        Op::write("insights.act", "Take the suggested step").facts_in(crate::says::of("insights.act")).shows_or(crate::yes::work::suggestion).describe(
            "Runs the insight's suggested operation, with exactly the permissions of calling it yourself.",
        ),
        |c: Ctx, i: Id| async move { insights::act(&c, &i.id).await },
    );
    o.add(
        Op::write("insights.scan", "Look for new insights now").facts_in(crate::says::of("insights.scan")),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            let out: Scan = c.write(|tx| insights::scan(tx, &ws))?;
            insights::add_reasoning(&c.k, &ws, &out.new).await?;
            Ok(out)
        },
    );
    o.add(
        Op::write("insights.raise", "Raise an insight").facts_in(crate::says::of("insights.raise")).describe("For Chausar's own modules, such as dashboard alerts. The same key and fingerprint never raise twice.").ui_only(),
        |c: Ctx, f: Finding| async move {
            let ws = c.workspace()?.to_string();
            let id = c.write(|tx| insights::raise_external(tx, &ws, f))?;
            Ok(json!({"id": id, "new": id.is_some()}))
        },
    );
    o.add(Op::read("briefings.today", "Today's briefing").facts_in(crate::says::of("briefings.today")).describe("Appointments, promises and invoices due today, drafts waiting, money in, and what needs attention. A short summary is written only when a model is connected."), |c: Ctx, _: chausar_kernel::Empty| async move {
        let b: Briefing = briefings::brief(&c, "today").await?;
        Ok(b)
    });
    o.add(
        Op::read("briefings.end_of_day", "End of day")
            .facts_in(crate::says::of("briefings.end_of_day"))
            .describe("What happened today, money in, what is still open, and what is due tomorrow."),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let b: Briefing = briefings::brief(&c, "end_of_day").await?;
            Ok(b)
        },
    );
    o.add(
        Op::read("money.goal", "Progress to the money goal").facts_in(crate::says::of("money.goal")).describe(
            "Exact paid, owed and goal amounts for this month in one currency, with the records behind them.",
        ),
        |c: Ctx, i: crate::money::reports::Period| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| crate::goal::goal(db, &ws, now, &i))
        },
    );
    o.add(
        Op::write("money.goal_save", "Set the monthly money goal")
            .facts_in(crate::says::of("money.goal_save")),
        |c: Ctx, i: crate::goal::GoalSave| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| crate::goal::goal_save(tx, &ws, i))
        },
    );
    s.job(DAILY, Daily);
    s.job(SCAN, ScanJob);
    s.subscribe("business.watch", &["objects", "money", "inbox", "workspaces"], Watch);
}

/// Schedule the daily run for every active workspace. Safe to call repeatedly.
pub fn schedule_all(k: &Kernel) -> Result<()> {
    let ids: Vec<String> = k.db().read(|c| {
        let mut q = c.prepare("SELECT id FROM workspaces WHERE state='active'")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    for ws in ids {
        k.db().write(|tx| {
            tx.enqueue(NewJob::new(&ws, DAILY, json!({})).dedupe(format!("{DAILY}:{ws}")).attempts(3))
                .map(|_| ())
        })?;
    }
    Ok(())
}

struct Daily;
#[async_trait::async_trait]
impl JobHandler for Daily {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let ws = j.workspace()?.to_string();
        j.write(|tx| docs::recurring_run(tx, &ws))?;
        let scan = j.write(|tx| insights::scan(tx, &ws))?;
        insights::add_reasoning(&j.k, &ws, &scan.new).await?;
        // Next run at six in the morning, workspace time.
        let now = j.k.now();
        let place = j.read(|c| util::place(c, &ws))?;
        let next = place.start_of(place.day(now) + chrono::Days::new(1)) + 6 * 3_600_000;
        Ok(Outcome::Again { at: next })
    }
}

struct ScanJob;
#[async_trait::async_trait]
impl JobHandler for ScanJob {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let ws = j.workspace()?.to_string();
        let scan = j.write(|tx| insights::scan(tx, &ws))?;
        insights::add_reasoning(&j.k, &ws, &scan.new).await?;
        Ok(Outcome::Done(serde_json::to_value(scan)?))
    }
}

struct Watch;
#[async_trait::async_trait]
impl Subscriber for Watch {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.clone() else {
            return Ok(());
        };
        if e.topic == "workspaces" {
            if e.kind == "created" {
                k.db().write(|tx| {
                    tx.enqueue(
                        NewJob::new(&e.entity_id, DAILY, json!({}))
                            .dedupe(format!("{DAILY}:{}", e.entity_id))
                            .attempts(3),
                    )?;
                    crate::briefing_send::schedule(tx, &e.entity_id)?;
                    crate::watch::schedule(tx, &e.entity_id).map(|_| ())
                })?;
            }
            return Ok(());
        }
        if e.topic == "inbox" && matches!(e.kind.as_str(), "received" | "sent") {
            let thread = e.data.get("thread_id").and_then(Value::as_str).unwrap_or(&e.entity_id).to_string();
            // Auto-replies, bounces, group mail and opt-outs do not wait for an answer.
            let automatic =
                ["auto_submitted", "x_autoreply", "delivery_failure", "group", "opted_out"].iter().any(|k| {
                    e.data.get(*k).is_some_and(|v| !(v.is_null() || *v == Value::Bool(false) || v == "no"))
                });
            if e.kind == "received" && automatic {
                return Ok(());
            }
            let about = e
                .data
                .get("person_id")
                .or_else(|| e.data.get("about"))
                .and_then(|a| a.get("id").or(Some(a)))
                .and_then(Value::as_str)
                .map(str::to_string);
            let title = e
                .data
                .get("subject")
                .or_else(|| e.data.get("title"))
                .or_else(|| e.data.get("from_name"))
                .and_then(Value::as_str)
                .map(|s| s.chars().take(200).collect::<String>());
            let col = if e.kind == "received" { "last_in" } else { "last_out" };
            k.db().write(|tx| {
                tx.execute(
                    &format!(
                        "INSERT INTO insight_threads(thread_id, workspace_id, about, {col}, title) VALUES(?1,?2,?3,?4,?5)
                         ON CONFLICT(thread_id) DO UPDATE SET {col}=max(coalesce({col},0), ?4), about=coalesce(?3, about), title=coalesce(?5, title)"
                    ),
                    params![thread, ws, about, e.at, title],
                )?;
                Ok(())
            })?;
        }
        // Re-check soon, once, however many changes arrive meanwhile. Insight changes do not count.
        if matches!(e.topic.as_str(), "objects" | "money" | "inbox") {
            let at = k.now() + 30_000;
            k.db().write(|tx| {
                tx.enqueue(
                    NewJob::new(&ws, SCAN, json!({})).dedupe(format!("{SCAN}:{ws}")).at(at).attempts(2),
                )
                .map(|_| ())
            })?;
        }
        Ok(())
    }
}
