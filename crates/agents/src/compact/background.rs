//! Prepare a summary only after an ordinary owner reply crossed the workspace
//! threshold. No live session is touched and no job carries conversation text.
use super::{experiments, policy, prepare};
use crate::{
    agent, brain,
    conversation::{self, ConversationKind, ConversationState},
    forget,
    run::{self, Run, RunKind, RunState},
    types::Budget,
};
use chausar_kernel::{
    Actor, Dispatch, JobCtx, JobHandler, MINUTE, Ms, NewEvent, NewJob, Outcome, Result, Setup, Tx, base, hold,
};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const JOB: &str = "agents.background_summary";
const TURN: u32 = 500_000;

#[derive(Serialize, Deserialize)]
struct Request {
    run: String,
    consent: String,
    client: String,
    threshold: usize,
    mark: i64,
    expires: Ms,
}

fn client(r: &Resolved) -> String {
    let identity = json!([r.provider_id, r.client_id, r.model, r.effort]);
    hex::encode(Sha256::digest(identity.to_string()))
}

// The same public job read must not reveal the settings revision, or
// make it possible to correlate that revision between workspaces.
fn consent(revision: &str, run: &str) -> String {
    hex::encode(Sha256::digest(format!("{revision}:{run}")))
}

fn eligible(run: &Run) -> bool {
    run.kind == RunKind::Chat
        && run.actor == Actor::Owner
        && run.state == RunState::Done
        && run.turn == 1
        && run.parent_run_id.is_none()
        && run.task_id.is_none()
        && run.tried.is_empty()
        && run.budget == Budget::default()
}

pub(crate) fn consider(tx: &Tx, run: &Run, r: &Resolved, started: i64) -> Result<()> {
    if !eligible(run) {
        return Ok(());
    }
    let Some(revision) = experiments::consent(tx)? else { return Ok(()) };
    let ws = &run.workspace_id;
    let threshold = policy::read(tx, ws)?.history_tokens;
    // Cheap upper bound on plain text. Leave exact token counting, message
    // decoding and privacy checks to the worker, outside this write lock.
    let changed = tx
        .prepare_cached("SELECT 1 FROM events WHERE seq>? AND topic='settings' AND entity_id=?")?
        .exists(params![started, experiments::KEY])?;
    if changed
        || !tx
            .prepare_cached(
                "SELECT 1 FROM conversations c JOIN messages m ON m.conversation_id=c.id
                 WHERE c.id=? AND c.kind='direct' AND c.state='open' AND m.seq>c.summary_upto
                 GROUP BY c.id HAVING sum(length(cast(m.text AS BLOB))+1)>? AND count(*) BETWEEN 3 AND 2000",
            )?
            .exists(params![run.conversation_id, threshold as i64])?
    {
        return Ok(());
    }
    let request = Request {
        run: run.id.clone(),
        consent: consent(&revision, &run.id),
        client: client(r),
        threshold,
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
    fn current(&self, db: &Connection, run: &Run, now: Ms) -> Result<bool> {
        let (ws, id) = (&run.workspace_id, &run.conversation_id);
        if now >= self.expires
            || experiments::consent(db)?.is_none_or(|rev| consent(&rev, &run.id) != self.consent)
            || policy::read(db, ws)?.history_tokens != self.threshold
            || base::workspace(db, ws)?.state != base::WorkspaceState::Active
            || hold::is_held(db, ws)?
            || forget::since(db, ws, self.mark)?
            || conversation::history_changed_since(db, id, self.mark)?
            || db
                .prepare_cached(
                    "SELECT 1 FROM events WHERE seq>?1 AND
                     ((workspace_id=?2 AND topic='messages' AND json_extract(data,'$.conversation_id')=?3)
                      OR (topic='providers' AND entity_id=(
                          SELECT provider FROM messages WHERE run_id=?4 ORDER BY seq DESC LIMIT 1)))",
                )?
                .exists(params![self.mark, ws, id, run.id])?
        {
            return Ok(false);
        }
        let chat = conversation::in_workspace(db, ws, id)?;
        let a = agent::in_workspace(db, ws, &run.agent_id)?;
        let choice = chat.choice.unwrap_or(Choice {
            provider_id: a.profile.provider_id,
            model: a.profile.model,
            effort: a.profile.effort,
        });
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
            || a.profile.budget != Budget::default()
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
    let Some(plan) = job.read(|db| {
        if !request.current(db, &run, job.k.now())? {
            return Ok(None);
        }
        prepare(db, id, Some(request.threshold))
    })?
    else {
        return Ok(());
    };
    let Some(hub) = job.k.ext::<ProviderHub>() else { return Ok(()) };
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
    let mut result = None;
    job.external(
        JOB,
        &format!("{JOB}:{}", run.id),
        "Summarise an idle chat",
        json!({"run_id":run.id}),
        || async {
            let Ok(mut r) = hub.resolve(&job.k, ws, &run.choice) else {
                return Dispatch::Confirmed(json!({"skipped":true}));
            };
            let caps = r.runtime.capabilities();
            if job.cancel.is_cancelled()
                || client(&r) != request.client
                || caps.sessions
                || caps.executes
                || !matches!(job.read(|db| request.current(db, &run, job.k.now())), Ok(true))
            {
                return Dispatch::Confirmed(json!({"skipped":true}));
            }
            r.model.get_or_insert(model);
            match brain::background(job, thought, r).await {
                Ok(answer) => {
                    result = Some(answer.text);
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
    if !hub.resolve(&job.k, ws, &run.choice).is_ok_and(|r| client(&r) == request.client) {
        return Ok(());
    }
    job.write(|tx| {
        if !job.cancel.is_cancelled() && request.current(tx, &run, tx.now)? && plan.save(tx, ws, id, text)? {
            tx.emit(NewEvent::new(ws, "conversations", "updated", id, json!({})))?;
        }
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, Background);
}
