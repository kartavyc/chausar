use super::{Issue, RECENT, Source, Target, sources, target};
use crate::calendar::{RemoteEvent, hub, ingest::Pages, managed, verify_sync};
use crate::content_hash;
use chausar_kernel::{
    ById, Code, Ctx, DAY, Error, JobCtx, JobHandler, Kernel, MINUTE, Ms, NewJob, Outcome, Result, Setup, Tx,
    hold,
    rusqlite::{Connection as Db, params},
};
use serde_json::json;
use std::collections::BTreeMap;

// The queue runs once at the next known start, or at the next refresh if that comes sooner.
const JOB: &str = "kernel.calendar_reminders";
const EVERY: Ms = 2 * MINUTE;
const GRACE: Ms = 2 * MINUTE;
const WINDOW: Ms = 2 * DAY;

pub(super) fn enqueue(tx: &Tx, ws: &str, revision: &str) -> Result<()> {
    tx.enqueue(NewJob::new(ws, JOB, json!({"id":revision})).dedupe(revision))?;
    Ok(())
}

pub(crate) fn schedule_all(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let mut q = tx.prepare("SELECT workspace_id,revision FROM cal_reminder_sources")?;
        for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (ws, revision) = row?;
            enqueue(tx, &ws, &revision)?;
            // A saved deadline can be far enough out that edits made while stopped would be missed.
            advance_job(tx, &ws, &revision, tx.now)?;
        }
        Ok(())
    })
}

fn advance_job(tx: &Tx, ws: &str, revision: &str, next: Ms) -> Result<()> {
    tx.execute(
        "UPDATE jobs SET run_at=min(run_at,?1) WHERE workspace_id=?2 AND kind=?3 AND dedupe=?4 AND state='queued'",
        params![next, ws, JOB, revision],
    )?;
    Ok(())
}

fn current(db: &Db, ws: &str, revision: &str) -> Result<Option<Source>> {
    Ok(sources(db, ws)?.into_iter().find(|s| s.revision == revision))
}

fn access() -> Error {
    Error::new(Code::NotFound, "The selected calendar is no longer accessible.")
}

fn bound(db: &Db, ws: &str, source: &Source) -> Result<Option<Target>> {
    Ok(target(db, ws, &source.calendar_id)?.filter(|t| t.binding == source.binding))
}

fn still_selected(ctx: &Ctx, ws: &str, source: &Source, target: &Target) -> Result<()> {
    ctx.read(|db| {
        if ctx.cancel.is_cancelled() || hold::is_held(db, ws)? || current(db, ws, &source.revision)?.is_none()
        {
            return Err(access());
        }
        verify_sync(db, ws, &target.account)
    })
}

async fn snapshot(ctx: &Ctx, ws: &str, source: &Source, t: &Target) -> Result<BTreeMap<String, RemoteEvent>> {
    if !managed::list(ctx, &t.account).await?.iter().any(|cal| cal.external_id == t.external_id) {
        return Err(access());
    }
    let at = ctx.k.now();
    let mut pages = Pages::default();
    let mut events = BTreeMap::new();
    loop {
        still_selected(ctx, ws, source, t)?;
        for event in pages.events(ctx, &t.account, &t.external_id, at - RECENT, at + WINDOW).await? {
            let id = content_hash(&json!([source.binding, event.external_id]));
            // A duplicate across pages can be a list that shifted during this read. Try again.
            if events.insert(id, event).is_some() {
                return Err(managed::changed());
            }
        }
        if pages.complete() {
            return Ok(events);
        }
    }
}

pub(super) fn remove_missing(tx: &Tx, ws: &str, calendar_id: &str, present: &[String]) -> Result<()> {
    let present = serde_json::to_string(present)?;
    tx.execute(
        "DELETE FROM cal_reminders WHERE workspace_id=?1 AND calendar_id=?2 AND alerted_at IS NULL
           AND id NOT IN (SELECT value FROM json_each(?3))",
        params![ws, calendar_id, present],
    )?;
    tx.execute(
        "UPDATE cal_reminders SET title=NULL,starts_at=NULL WHERE workspace_id=?1 AND calendar_id=?2
           AND starts_at IS NOT NULL AND id NOT IN (SELECT value FROM json_each(?3))",
        params![ws, calendar_id, present],
    )?;
    Ok(())
}

fn title(title: &str) -> String {
    title
        .split_whitespace()
        .filter(|word| {
            let lower = word.to_ascii_lowercase();
            !lower.contains("://") && !lower.starts_with("www.")
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

fn reconcile(tx: &Tx, ws: &str, source: &Source, events: BTreeMap<String, RemoteEvent>) -> Result<Ms> {
    let mut present = Vec::new();
    let mut next = tx.now + EVERY;
    for (id, e) in events {
        if e.cancelled
            || e.all_day
            || !e.reminder_meeting
            || e.start_at < source.selected_at
            || e.start_at <= tx.now - RECENT
            || e.start_at > tx.now + WINDOW
        {
            continue;
        }
        let alert = (e.start_at <= tx.now && e.start_at > tx.now - GRACE).then_some(tx.now);
        if e.start_at > tx.now {
            next = next.min(e.start_at);
        } else if alert.is_none() {
            // A restart or outage after the grace period must not create a late alert.
            if tx.execute(
                "UPDATE cal_reminders SET title=? WHERE id=? AND alerted_at IS NOT NULL AND starts_at=?",
                params![title(&e.title), id, e.start_at],
            )? > 0
            {
                present.push(id);
            }
            continue;
        }
        tx.execute(
            "INSERT INTO cal_reminders(id,workspace_id,calendar_id,title,starts_at,alerted_at) VALUES(?,?,?,?,?,?)
               ON CONFLICT(id) DO UPDATE SET title=excluded.title,starts_at=excluded.starts_at,
               alerted_at=coalesce(cal_reminders.alerted_at,excluded.alerted_at)",
            params![id,ws,source.calendar_id,title(&e.title),e.start_at,alert],
        )?;
        present.push(id);
    }
    remove_missing(tx, ws, &source.calendar_id, &present)?;
    Ok(next)
}

pub(super) async fn check(ctx: &Ctx, ws: &str, revision: &str) -> Result<Option<Ms>> {
    let hub = hub(ctx)?;
    let lock = hub.refresh_lock(&format!("calendar_reminder:{revision}"));
    let _guard = lock.lock().await;
    let Some((source, original)) = ctx.read(|db| {
        if ctx.cancel.is_cancelled() || hold::is_held(db, ws)? {
            return Ok(None);
        }
        let Some(source) = current(db, ws, revision)? else {
            return Ok(None);
        };
        let t = bound(db, ws, &source)?;
        Ok(Some((source, t)))
    })?
    else {
        return Ok(None);
    };
    let found = match &original {
        Some(target) => snapshot(ctx, ws, &source, target).await,
        None => Err(access()),
    };
    ctx.write(|tx| {
        if ctx.cancel.is_cancelled() || hold::is_held(tx, ws)? || current(tx, ws, revision)?.is_none() {
            return Ok(None);
        }
        let current_target = bound(tx, ws, &source)?;
        let found = match (&original, &current_target) {
            (_, None) => Err(access()),
            (Some(before), Some(_)) if verify_sync(tx, ws, &before.account).is_ok() => found,
            _ => return Ok(Some(tx.now + EVERY)),
        };
        let (next, issue) = match found {
            Ok(events) => (reconcile(tx, ws, &source, events)?, None),
            Err(e) if matches!(e.code, Code::AuthRequired | Code::Denied | Code::NotFound) => {
                remove_missing(tx, ws, &source.calendar_id, &[])?;
                (tx.now + EVERY, Some("access"))
            }
            Err(e) => {
                let wait = e.data.as_ref().and_then(|d| d["retry_after"].as_i64()).unwrap_or(EVERY / 1000);
                (tx.now + 1000 * wait.clamp(EVERY / 1000, DAY / 1000), Some("connection"))
            }
        };
        tx.execute(
            "UPDATE cal_reminder_sources SET issue=?,checked_at=? WHERE revision=?",
            params![issue, tx.now, revision],
        )?;
        if issue.is_none() {
            advance_job(tx, ws, revision, next)?;
        }
        Ok(Some(next))
    })
}

struct Refresh;

#[async_trait::async_trait]
impl JobHandler for Refresh {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ById { id } = job.payload()?;
        match check(&job, job.workspace()?, &id).await? {
            Some(at) => Ok(Outcome::Again { at }),
            None => Outcome::done(),
        }
    }
}

pub(super) fn register_job(s: &mut Setup) {
    s.job(JOB, Refresh);
}
