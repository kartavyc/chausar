//! Prepare a summary when an ordinary owner reply leaves its chat under pressure.
//! No live session is touched and no job carries conversation text.
use super::{KEEP, policy, prepare, reading_route, summary_budget};
use crate::{
    agent, background_review, context,
    conversation::{self, ConversationKind, ConversationState},
    forget,
    run::{self, Run, RunKind, RunState},
};
use chausar_kernel::{
    Actor, Dispatch, JobCtx, JobHandler, MINUTE, Ms, NewEvent, NewJob, Outcome, Result, Setup, Tx, base, hold,
};
use chausar_providers::{ProviderHub, Resolved};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

const JOB: &str = "agents.background_summary";
const TURN: u32 = 500_000;

#[derive(Serialize, Deserialize)]
struct Request {
    run: String,
    consent: String,
    client: String,
    threshold: usize,
    #[serde(default)]
    measured: bool,
    mark: i64,
    expires: Ms,
}

pub(super) fn eligible(run: &Run) -> bool {
    run.kind == RunKind::Chat
        && run.actor == Actor::Owner
        && run.state == RunState::Done
        && run.turn == 1
        && run.parent_run_id.is_none()
        && run.task_id.is_none()
        && run.tried.is_empty()
        && super::fits(&run.budget)
}

pub(crate) fn consider(tx: &Tx, run: &Run, r: &Resolved, started: i64) -> Result<()> {
    if !eligible(run) || super::deferred::pending(tx, &run.conversation_id)?.is_some() {
        return Ok(());
    }
    let caps = r.runtime.capabilities();
    if caps.sessions {
        return super::local::consider(tx, run, r);
    }
    let ws = &run.workspace_id;
    let Some(consent) = background_review::stamp(tx, ws, &run.agent_id, &run.id)? else { return Ok(()) };
    if caps.executes {
        return Ok(());
    }
    let policy = policy::effective(tx, ws, r)?;
    let threshold = policy.history_tokens;
    let client = reading_route(r);
    let reading = context::session(tx, &run.conversation_id, &run.agent_id, &r.provider_id)?;
    let measured = reading.reading_route.as_deref() == Some(client.as_str())
        && policy.at_pressure(reading.used, reading.window);
    // Cheap upper bound on plain text. Leave exact token counting, message
    // decoding and privacy checks to the worker, outside this write lock.
    let changed = tx
        .prepare_cached("SELECT 1 FROM events WHERE seq>? AND topic='background_reviews' AND workspace_id=?")?
        .exists(params![started, ws])?;
    if changed
        || !tx
            .prepare_cached(
                "SELECT 1 FROM conversations c JOIN messages m ON m.conversation_id=c.id
                 WHERE c.id=? AND c.kind='direct' AND c.state='open' AND m.seq>c.summary_upto
                 GROUP BY c.id HAVING (?2 OR sum(length(cast(m.text AS BLOB))+1)>?3)
                 AND count(*) BETWEEN 3 AND 2000",
            )?
            .exists(params![run.conversation_id, measured, threshold as i64])?
    {
        return Ok(());
    }
    let request = Request {
        run: run.id.clone(),
        consent,
        client,
        threshold,
        measured,
        mark: forget::mark(tx)?,
        expires: tx.now + 10 * MINUTE,
    };
    tx.enqueue(
        NewJob::new(ws, JOB, json!(request))
            .at(tx.now + MINUTE)
            .lane(format!("{JOB}:{ws}"))
            .dedupe(format!("{JOB}:{}", run.id))
            .attempts(1)
            .priority(-5),
    )?;
    Ok(())
}

impl Request {
    fn reading(&self, db: &Connection, run: &Run) -> Result<context::Session> {
        let provider: Option<String> = db
            .query_row(
                "SELECT provider FROM messages WHERE conversation_id=? AND run_id=? AND sender='agent'
                 AND provider IS NOT NULL ORDER BY seq DESC LIMIT 1",
                params![run.conversation_id, run.id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(provider) = provider {
            let reading = context::session(db, &run.conversation_id, &run.agent_id, &provider)?;
            if reading.reading_route.as_deref() == Some(self.client.as_str()) {
                return Ok(reading);
            }
        }
        Ok(context::Session::default())
    }

    fn current(&self, db: &Connection, hub: &ProviderHub, run: &Run, now: Ms) -> Result<bool> {
        let (ws, id) = (&run.workspace_id, &run.conversation_id);
        let Ok(r) = hub.resolve_in(db, ws, &run.choice) else { return Ok(false) };
        if reading_route(&r) != self.client {
            return Ok(false);
        }
        let policy = policy::effective(db, ws, &r)?;
        // Workspace update events don't identify individual settings. Check
        // the event too so switching timing away and back can't revive work.
        if now >= self.expires
            || background_review::stamp(db, ws, &run.agent_id, &run.id)?.as_deref() != Some(&self.consent)
            || policy.history_tokens != self.threshold
            || base::workspace(db, ws)?.state != base::WorkspaceState::Active
            || hold::is_held(db, ws)?
            || forget::since(db, ws, self.mark)?
            || conversation::history_changed_since(db, id, self.mark)?
            || db
                .prepare_cached(
                    "SELECT 1 FROM events WHERE seq>?1 AND
                     ((topic='settings' AND entity_id IN (?5, ?6))
                      OR (workspace_id=?2 AND topic='messages' AND json_extract(data,'$.conversation_id')=?3)
                      OR (workspace_id=?2 AND topic='conversations' AND entity_id=?3 AND kind IN ('context_compaction_requested','context_compacted'))
                      OR (workspace_id=?2 AND topic='workspaces' AND entity_id=?2 AND kind='updated')
                      OR (topic='providers' AND entity_id=(
                          SELECT provider FROM messages WHERE run_id=?4 ORDER BY seq DESC LIMIT 1)))",
                )?
                .exists(params![self.mark, ws, id, run.id, policy::SERVER, policy::provider_key(ws, &r)])?
        {
            return Ok(false);
        }
        if self.measured {
            let reading = self.reading(db, run)?;
            if !policy.at_pressure(reading.used, reading.window) {
                return Ok(false);
            }
        }
        let chat = conversation::in_workspace(db, ws, id)?;
        let a = agent::in_workspace(db, ws, &run.agent_id)?;
        let choice = a.ai(chat.choice.as_ref());
        if chat.kind != ConversationKind::Direct
            || chat.state != ConversationState::Open
            || chat.origin == "history_import"
            || chat.channel_id.is_some()
            || chat.parent_id.is_some()
            || chat.agent_ids != [run.agent_id.as_str()]
            || chat.next_ai.is_some()
            || !chat.active.is_empty()
            || chat.queued != 0
            || choice != run.choice
            || a.hidden
            || a.state != agent::AgentState::Active
            || !super::fits(&a.profile.budget)
        {
            return Ok(false);
        }
        // A saved manual request, an unfinished run (including over budget)
        // or a change of audience always has priority over this experiment.
        Ok(db.prepare_cached(
            "SELECT 1 FROM messages m JOIN agent_sessions s ON s.conversation_id=m.conversation_id
             AND s.agent_id=m.agent_id AND s.provider_id=m.provider
             WHERE m.conversation_id=?1 AND m.run_id=?2 AND m.sender='agent'
             AND m.model IS NOT NULL
             AND EXISTS (SELECT 1 FROM run_inputs i JOIN messages q ON q.id=i.ref
                 WHERE i.run_id=m.run_id AND i.kind='message' AND i.turn=m.turn
                   AND q.conversation_id=?1 AND q.sender='owner' AND q.seq<m.seq)
             AND m.seq=(SELECT max(seq) FROM messages WHERE conversation_id=?1)
             AND s.session IS NULL AND NOT EXISTS (
                SELECT 1 FROM agent_sessions WHERE conversation_id=?1 AND (compact_next OR session IS NOT NULL))
             AND NOT EXISTS (SELECT 1 FROM runs WHERE conversation_id=?1 AND state NOT IN ('done','stopped','failed'))
             AND NOT EXISTS (
                SELECT 1 FROM messages h JOIN message_parts p ON h.id=p.message_id
                WHERE h.conversation_id=?1 AND (h.sender NOT IN ('owner','agent') OR h.edited_at IS NOT NULL
                  OR h.state<>'complete' OR json_extract(p.body,'$.type')<>'text'
                  OR (h.sender='agent' AND (h.agent_id IS NOT m.agent_id OR h.provider IS NOT m.provider
                    OR h.model IS NOT m.model))))"
        )?.exists(params![id, run.id])?)
    }
}

struct Background;

#[async_trait::async_trait]
impl JobHandler for Background {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        if job.job.attempts > 1 {
            return Outcome::done();
        }
        let request: Request = job.payload()?;
        job.step("summary", || async {
            // A declined, stale or failed sample must never block a fresh turn.
            if sample(&job, &request).await.is_err() {
                tracing::debug!(run = %request.run, "background summary unavailable");
            }
            Ok(())
        })
        .await?;
        Outcome::done()
    }
}

async fn sample(job: &JobCtx, request: &Request) -> Result<()> {
    let ws = job.workspace()?;
    let run = job.read(|db| run::in_workspace(db, ws, &request.run))?;
    if !eligible(&run) {
        return Ok(());
    }
    let id = &run.conversation_id;
    let Some(hub) = job.k.ext::<ProviderHub>() else { return Ok(()) };
    let Some(plan) = job.read(|db| {
        if !request.current(db, &hub, &run, job.k.now())? {
            return Ok(None);
        }
        let budget = summary_budget(request.reading(db, &run)?.window);
        let keep = if request.measured { KEEP.min(budget / 2) } else { KEEP };
        prepare(db, id, (!request.measured).then_some(request.threshold), keep, budget)
    })?
    else {
        return Ok(());
    };
    if !crate::redact::safe_to_share(&plan.prompt) || hub.has_usage(&job.k, ws, &run.id, TURN)? {
        return Ok(());
    }
    // When the account chose a model implicitly, pin the one that
    // actually answered instead of asking it to pick a default again.
    let model: String = job.read(|db| {
        Ok(db.query_row(
            "SELECT model FROM messages WHERE conversation_id=? AND run_id=? ORDER BY seq DESC LIMIT 1",
            params![id, run.id],
            |row| row.get(0),
        )?)
    })?;
    let mut thought = plan.request(&run.choice, Some(&run.agent_id), &run.id);
    thought.turn = TURN;
    thought.choice.model = Some(model);
    let source = hub.resolve(&job.k, ws, &run.choice)?;
    thought.choice.provider_id = Some(source.provider_id);
    let mut result = None;
    job.external(
        JOB,
        &format!("{JOB}:{}", run.id),
        "Summarise an idle chat",
        json!({"run_id":run.id}),
        || async {
            match background_review::sample(job, thought, &request.consent, &run.id, |tx| {
                request.current(tx, &hub, &run, tx.now)
            })
            .await
            {
                Ok(answer) => {
                    result = answer.map(|answer| answer.text);
                    Dispatch::Confirmed(json!(null))
                }
                Err(_) => Dispatch::Unknown("Summarise an idle chat".into()),
            }
        },
    )
    .await?;
    let Some(text) = result.as_deref().map(str::trim).filter(|s| {
        !s.is_empty() && crate::context::tokens(s) <= super::KEEP && crate::redact::safe_to_share(s)
    }) else {
        return Ok(());
    };
    if !hub.resolve(&job.k, ws, &run.choice).is_ok_and(|r| reading_route(&r) == request.client) {
        return Ok(());
    }
    job.write(|tx| {
        if !job.cancel.is_cancelled()
            && request.current(tx, &hub, &run, tx.now)?
            && background_review::allowed(tx, job, ws, &run.agent_id, &run.id, &request.consent, false)?
            && plan.save(tx, ws, id, text)?
        {
            tx.emit(NewEvent::new(ws, "conversations", "updated", id, json!({})))?;
        }
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, Background);
}
