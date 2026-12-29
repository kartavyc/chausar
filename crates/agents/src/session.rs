//! A runtime's own copy of a conversation. When ours goes, theirs has to go too: deleting a
//! conversation or a memory means little while a provider's session still holds the words.

use crate::message;
use crate::run::Run;
use crate::types::Part;
use chausar_kernel::{Code, Error, JobCtx, JobHandler, Ms, NewJob, Outcome, Result, SECOND, Setup, Tx};
use chausar_providers::runtime::{SessionRemoval, Usage};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod destination;
pub(crate) use destination::{Origin, destination};

#[derive(Clone, Copy, Default)]
pub(super) enum Reason<'a> {
    #[default]
    Other,
    Transcript {
        channel: bool,
    },
    Removal(&'a str),
}

pub(super) const JOB: &str = "agents.leave_session";

/// Ask the runtime to delete its copy after the turn that used it has settled.
/// Only for sessions given up on purpose. A session id that merely changed can be the same session.
pub fn leave(tx: &Tx, ws: &str, provider: &str, session: &str, conversation: Option<&str>) -> Result<()> {
    // Without a turn or a saved binding there is no evidence of a managed login.
    Origin { provider: provider.into(), proof: None }.leave(tx, ws, session, conversation)
}

fn key(session: &str) -> &str {
    session.rsplit_once('#').map_or(session, |(id, _)| id)
}

fn lane(provider: &str, session: &str) -> Result<String> {
    Ok(format!("leave:{}", serde_json::to_string(&(provider, key(session)))?))
}

fn enqueue(
    tx: &Tx,
    ws: &str,
    origin: &Origin,
    session: &str,
    conversation: Option<&str>,
    runs: &[String],
    reason: Reason<'_>,
) -> Result<()> {
    let provider = &origin.provider;
    let removal = match reason {
        Reason::Removal(id) => Some(id),
        _ => None,
    };
    let what = json!({
        "provider_id": provider, "session": session, "conversation_id": conversation, "runs": runs,
        "channel_history": matches!(reason,Reason::Transcript{channel:true}),
        "transcript": matches!(reason,Reason::Transcript{..}),
        "removal": removal, "destination": origin.verified(tx)?
    });
    // Every release records its own settling turns. A running job may already have seen
    // the binding we are taking away, so reusing that job could lose this release.
    tx.enqueue(NewJob::new(ws, JOB, what).lane(lane(provider, session)?))?;
    Ok(())
}

pub(super) fn leave_from_turn(tx: &Tx, run: &Run, origin: &Origin, session: &str) -> Result<()> {
    // A cancelled turn can still return a previously unknown session. Attach
    // it to its deletion even when the original chat has already gone.
    let removal: Option<String> = tx
        .query_row(
            "SELECT data->>'$.cleanup' FROM events WHERE workspace_id=?1 AND entity_id=?2
         AND topic='agents' AND kind='deleted' AND NOT EXISTS(SELECT 1 FROM agents WHERE id=?2)
         ORDER BY seq DESC LIMIT 1",
            params![run.workspace_id, run.agent_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let cleared: Option<bool> = tx.query_row(
        "SELECT coalesce(data->>'$.channel_history',0) FROM events WHERE workspace_id=?1 AND entity_id=?2
         AND topic='conversations' AND kind IN ('cleared','deleted') AND NOT EXISTS(SELECT 1 FROM runs WHERE id=?3)
         ORDER BY seq DESC LIMIT 1",params![run.workspace_id,run.conversation_id,run.id],|r| r.get(0)).optional()?;
    let reason = removal
        .as_deref()
        .map(Reason::Removal)
        .or_else(|| cleared.map(|channel| Reason::Transcript { channel }))
        .unwrap_or_default();
    enqueue(
        tx,
        &run.workspace_id,
        origin,
        session,
        Some(&run.conversation_id),
        std::slice::from_ref(&run.id),
        reason,
    )
}

/// Give up the sessions of a conversation: all of them, or one agent's, or that with one provider.
pub fn drop_all(tx: &Tx, conversation: &str, agent: Option<&str>, provider: Option<&str>) -> Result<()> {
    let runs = open_turns(tx, conversation, agent)?;
    release(tx, conversation, agent, provider, &runs, Reason::Other)
}

/// The provider already has private arguments, even if it never reaches the tool host.
pub(super) fn release_private(tx: &Tx, run: &Run, origin: &Origin, session: Option<&str>) -> Result<()> {
    let provider = origin.provider.as_str();
    if !crate::run::holds(tx, &run.id, run.turn)? {
        // A late event can still affect the session this turn used. Leave a replacement alone.
        let bound: Option<String> = tx
            .query_row(
                "SELECT session FROM agent_sessions WHERE conversation_id=? AND agent_id=? AND provider_id=?",
                [&run.conversation_id, &run.agent_id, provider],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if !bound.as_deref().zip(session).is_some_and(|(bound, used)| key(bound) == key(used)) {
            return session.map_or(Ok(()), |id| leave_from_turn(tx, run, origin, id));
        }
    }
    let mut runs = open_turns(tx, &run.conversation_id, Some(&run.agent_id))?;
    if !runs.contains(&run.id) {
        runs.push(run.id.clone());
    }
    release(tx, &run.conversation_id, Some(&run.agent_id), Some(provider), &runs, Reason::Other)
}

pub(super) fn open_turns(
    tx: &rusqlite::Connection,
    conversation: &str,
    agent: Option<&str>,
) -> Result<Vec<String>> {
    let mut q = tx.prepare_cached(
        "SELECT id FROM runs WHERE conversation_id=?1 AND (?2 IS NULL OR agent_id=?2)
         AND (turn_open=1 OR state='working')",
    )?;
    Ok(q.query_map(params![conversation, agent], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn release(
    tx: &Tx,
    conversation: &str,
    agent: Option<&str>,
    provider: Option<&str>,
    runs: &[String],
    reason: Reason<'_>,
) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT c.workspace_id, s.provider_id, min(s.session),
           CASE WHEN count(*)=count(s.destination) AND min(s.destination)=max(s.destination)
                THEN min(s.destination) END
         FROM agent_session_history s
         JOIN conversations c ON c.id=s.conversation_id
         WHERE s.conversation_id=?1 AND (?2 IS NULL OR s.agent_id=?2) AND (?3 IS NULL OR s.provider_id=?3)
         GROUP BY c.workspace_id,s.provider_id,s.session_key",
    )?;
    let all: Vec<(String, Origin, String)> = q
        .query_map(params![conversation, agent, provider], |r| {
            Ok((r.get(0)?, Origin { provider: r.get(1)?, proof: r.get(3)? }, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute(
        "DELETE FROM agent_sessions WHERE conversation_id=?1 AND (?2 IS NULL OR agent_id=?2) AND (?3 IS NULL OR provider_id=?3)",
        params![conversation, agent, provider],
    )?;
    tx.execute(
        "DELETE FROM agent_session_history WHERE conversation_id=?1 AND (?2 IS NULL OR agent_id=?2) AND (?3 IS NULL OR provider_id=?3)",
        params![conversation, agent, provider],
    )?;
    for (ws, origin, session) in all {
        enqueue(tx, &ws, &origin, &session, Some(conversation), runs, reason)?;
    }
    Ok(())
}

pub(super) struct Seen<'a> {
    pub id: Option<&'a str>,
    pub upto: i64,
    pub usage: Option<&'a Usage>,
    pub had: bool,
    pub workspace_rules_revision: i64,
    pub reading_route: &'a str,
    pub required_ai: Option<&'a Choice>,
}

/// Remember the session of a turn. `had` says one was on record when the turn began: if it is gone
/// now, or the turn was cut off, something was deleted or forgotten meanwhile and this copy knows it.
pub(super) fn save(tx: &Tx, run: &Run, origin: &Origin, seen: Seen<'_>) -> Result<()> {
    let provider = origin.provider.as_str();
    if !crate::run::holds(tx, &run.id, run.turn)? {
        return seen.id.map_or(Ok(()), |s| leave_from_turn(tx, run, origin, s));
    }
    let there: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_sessions WHERE conversation_id=? AND agent_id=? AND provider_id=?)",
        [&run.conversation_id, &run.agent_id, provider],
        |r| r.get(0),
    )?;
    if seen.had && !there {
        return seen.id.map_or(Ok(()), |s| leave_from_turn(tx, run, origin, s));
    }
    if let Some(session) = seen.id {
        origin.remember(tx, run, session)?;
    }
    // Stamp the rules assembled for this turn, even if the owner applied a new
    // version while it ran. Older bindings stay in history for normal removal.
    tx.execute(
        "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at)
         VALUES(?1,?2,?3,?4,?5,json_set(coalesce(?6,'{}'),'$.workspace_rules_revision',?7,'$.reading_route',?9),?8)
         ON CONFLICT DO UPDATE SET session=excluded.session, seen_upto=excluded.seen_upto,
         usage=CASE WHEN ?6 IS NULL AND coalesce(usage->>'$.workspace_rules_revision',0)=?7
                    THEN usage ELSE excluded.usage END, updated_at=excluded.updated_at",
        params![
            run.conversation_id,
            run.agent_id,
            provider,
            seen.id,
            seen.upto,
            seen.usage.map(serde_json::to_string).transpose()?,
            seen.workspace_rules_revision,
            tx.now,
            seen.reading_route,
        ],
    )?;
    // Kept apart from the usage above, which stays as it was when a turn reports none.
    tx.execute(
        "UPDATE agent_sessions SET usage=CASE WHEN ?4 IS NULL THEN json_remove(usage,'$.required_ai')
           ELSE json_set(usage,'$.required_ai',json(?4)) END
         WHERE conversation_id=?1 AND agent_id=?2 AND provider_id=?3",
        params![
            run.conversation_id,
            run.agent_id,
            provider,
            seen.required_ai.map(serde_json::to_string).transpose()?
        ],
    )?;
    Ok(())
}

/// A program can keep the model a session began with. When the owner's one AI for every agent came,
/// went or changed since, and this turn runs on something else, begin again from Chausar's transcript.
/// The earlier copy stays on record for deletion.
pub(super) fn after_rule_change(tx: &Tx, run: &Run, provider: &str) -> Result<()> {
    tx.execute(
        "UPDATE agent_sessions SET session=NULL, seen_upto=0, usage='{}', updated_at=?4
         WHERE conversation_id=?1 AND agent_id=?2 AND provider_id=?3",
        params![run.conversation_id, run.agent_id, provider, tx.now],
    )?;
    Ok(())
}

#[derive(Deserialize)]
struct Left {
    provider_id: String,
    session: String,
    conversation_id: Option<String>,
    #[serde(default)]
    runs: Vec<String>,
    #[serde(default)]
    channel_history: bool,
    #[serde(default)]
    transcript: bool,
    destination: Option<String>,
    removal: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum CleanupOutcome {
    Pending,
    Deleted,
    Archived,
    Retained,
    Shared,
    Failed,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct Cleanup {
    provider_id: String,
    provider: String,
    outcome: CleanupOutcome,
}

pub(super) fn channel_cleanup(db: &rusqlite::Connection, ws: &str, chat: &str) -> Result<Vec<Cleanup>> {
    let mut q = db.prepare_cached(
        "SELECT DISTINCT j.payload->>'$.provider_id' AS provider_id,
            CASE j.state WHEN 'done' THEN coalesce(j.result->>'$.history', 'failed')
                 WHEN 'failed' THEN 'failed' WHEN 'cancelled' THEN 'failed' ELSE 'pending' END AS outcome
         FROM jobs j
         WHERE j.kind=?1 AND j.workspace_id=?2 AND j.payload->>'$.conversation_id'=?3
         ORDER BY provider_id, outcome",
    )?;
    let rows = q.query_map(params![JOB, ws, chat], |r| {
        Ok((r.get::<_, String>(0)?, chausar_kernel::enum_col(r, "outcome")?))
    })?;
    rows.map(|row| {
        let (provider_id, outcome) = row?;
        Ok(Cleanup { provider: provider_name(db, &provider_id), provider_id, outcome })
    })
    .collect()
}

pub(super) fn provider_name(db: &rusqlite::Connection, id: &str) -> String {
    db.query_row("SELECT name FROM providers WHERE id=?", [id], |r| r.get(0))
        .optional()
        .unwrap_or_default()
        .unwrap_or_else(|| id.to_string())
}

fn tell(tx: &Tx, ws: &str, l: &Left, queued_at: Ms, outcome: SessionRemoval) -> Result<()> {
    // Clearing a transcript also supersedes notices from cleanup already pending for that timeline.
    if outcome == SessionRemoval::Deleted
        || l.removal.is_some()
        || l.channel_history
        // A stopped turn can hand back a new session after the clear committed.
        // Never write its outcome back into the surviving conversation.
        || (l.transcript && tx.prepare_cached(
            "SELECT 1 FROM conversations WHERE id=? AND workspace_id=?",
        )?.exists(params![l.conversation_id, ws])?)
        || tx
            .prepare_cached(
                "SELECT 1 FROM events WHERE entity_id=? AND workspace_id=? AND at>=?
                 AND topic='conversations' AND kind='cleared'",
            )?
            .exists(params![l.conversation_id, ws, queued_at])?
    {
        return Ok(());
    }
    let to: Option<String> = tx
        .query_row(
            "SELECT id FROM conversations WHERE id=?1 AND workspace_id=?2 UNION ALL
             SELECT * FROM (SELECT c.id FROM conversations c JOIN conversation_agents m ON m.conversation_id=c.id JOIN agents a ON a.id=m.agent_id
             WHERE c.workspace_id=?2 AND c.kind='direct' AND a.lead=1 ORDER BY c.last_at DESC LIMIT 1) LIMIT 1",
            params![l.conversation_id, ws],
            |r| r.get(0),
        )
        .optional()?;
    let name = provider_name(tx, &l.provider_id);
    let text = match outcome {
        SessionRemoval::Deleted => return Ok(()),
        SessionRemoval::Archived => format!(
            "{name} archived its own copy of a conversation that was cleared here. The archive still exists in {name}."
        ),
        SessionRemoval::Retained => format!(
            "{name} could not delete its own copy of a conversation that was cleared here. A copy may still be available in {name}."
        ),
    };
    let Some(to) = to else { return Ok(()) };
    let said: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages WHERE conversation_id=? AND sender='chausar' AND text=?)",
        [&to, &text],
        |r| r.get(0),
    )?;
    if !said {
        message::note(tx, ws, &to, vec![Part::note(text)])?;
    }
    Ok(())
}

fn blockers(job: &JobCtx, l: &Left, lane: &str) -> Result<(bool, bool)> {
    job.read(|c| {
        let shared = c
            .prepare_cached("SELECT 1 FROM agent_session_history WHERE provider_id=? AND session_key=?")?
            .exists(params![l.provider_id, key(&l.session)])?;
        // Different chats can release the same session before their turns have all ended.
        let mut q = c.prepare_cached(
            "SELECT value FROM jobs, json_each(jobs.payload,'$.runs')
             WHERE lane=? AND state IN ('queued','running','waiting')",
        )?;
        let siblings = q.query_map([lane], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        let live = job.k.ext::<crate::run::live::Live>();
        let driving = live.as_ref().map(|live| live.driving()).unwrap_or_default();
        let busy = l
            .runs
            .iter()
            .chain(&siblings)
            .any(|id| driving.contains(id) || live.as_ref().is_some_and(|x| x.free.used(id)));
        Ok((shared, busy))
    })
}

fn earlier_result(job: &JobCtx, lane: &str) -> Result<Option<Outcome>> {
    job.read(|c| {
        let result: Option<Option<String>> = c
            .query_row(
                "SELECT result FROM jobs WHERE lane=?1 AND id<>?2 AND updated_at>=?3
             AND payload->>'$.destination'=(SELECT payload->>'$.destination' FROM jobs WHERE id=?2)
             AND (state='failed' OR (state='done' AND json_extract(result,'$.history')<>'shared'))
             ORDER BY updated_at DESC LIMIT 1",
                params![lane, job.job.id, job.job.created_at],
                |r| r.get(0),
            )
            .optional()?;
        match result {
            Some(Some(result)) => Ok(Some(Outcome::Done(serde_json::from_str(&result)?))),
            Some(None) => Err(unconfirmed()),
            None => Ok(None),
        }
    })
}

fn unconfirmed() -> Error {
    Error::new(Code::Conflict, "Provider history may still be available.")
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Attempt {
    Finished(SessionRemoval),
    Failed,
}

async fn remove_once(
    job: &JobCtx,
    runtime: &dyn chausar_providers::runtime::Runtime,
    session: &str,
) -> Result<Attempt> {
    job.step("provider_outcome", || async {
        // If the worker dies after dispatch, its next run must not repeat the provider action.
        let l: Left = job.payload()?;
        let first = job.k.db().write(|tx| {
            if l.destination.is_none() || l.destination != destination(tx, &l.provider_id)?
                || tx.prepare_cached("SELECT 1 FROM agent_session_history WHERE provider_id=? AND session_key=?")?
                    .exists(params![l.provider_id,key(session)])?
                || tx.prepare_cached("SELECT 1 FROM jobs j JOIN job_steps step ON step.job_id=j.id
                    WHERE j.lane=? AND step.name='provider_dispatched' AND j.id<>? AND NOT EXISTS(
                      SELECT 1 FROM job_steps WHERE job_id=j.id AND name='provider_outcome')")?
                    .exists(params![lane(&l.provider_id, session)?,job.job.id])?
            {
                return Ok(false);
            }
            Ok(tx.execute(
                "INSERT OR IGNORE INTO job_steps(job_id,name,output,at) VALUES(?,'provider_dispatched','null',?)",
                params![job.job.id, tx.now],
            )? == 1)
        })?;
        if !first {
            return Ok(Attempt::Failed);
        }
        Ok(match runtime.remove_session(session).await {
            Ok(result) => Attempt::Finished(result),
            Err(_) => Attempt::Failed,
        })
    })
    .await
}

struct Leave;
#[async_trait::async_trait]
impl JobHandler for Leave {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let l: Left = job.payload()?;
        let lane = lane(&l.provider_id, &l.session)?;
        let (shared, busy) = blockers(&job, &l, &lane)?;
        if busy {
            return Ok(Outcome::Again { at: job.k.now() + 5 * SECOND });
        }
        if shared {
            return Ok(Outcome::Done(json!({"history": "shared"})));
        }
        if l.destination.is_none() || l.destination != job.read(|db| destination(db, &l.provider_id))? {
            // Includes pre-upgrade requests that carry no proof of the intended account.
            return Ok(Outcome::Done(json!({"history": "retained"})));
        }
        if let Some(earlier) = earlier_result(&job, &lane)? {
            return Ok(earlier);
        }
        let runtime = job
            .k
            .ext::<ProviderHub>()
            .and_then(|hub| hub.history_runtime(&job.k, &l.provider_id, &l.session).ok());
        let attempt = match runtime {
            None => Attempt::Finished(SessionRemoval::Retained),
            Some(r) if r.removes_session_files(&l.session) => match r.remove_session(&l.session).await {
                Ok(outcome) => Attempt::Finished(outcome),
                Err(_) if job.job.attempts < job.job.max_attempts => {
                    return Err(Error::new(
                        Code::Unavailable,
                        "The provider’s local history could not be removed.",
                    ));
                }
                Err(_) => Attempt::Failed,
            },
            Some(r) => remove_once(&job, r.as_ref(), &l.session).await?,
        };
        let outcome = job.k.db().write(|tx| {
            // A successful reply cannot confirm deletion for a login that
            // changed during the request. Never dispatch again to find out.
            let outcome = match attempt {
                Attempt::Finished(outcome) if l.destination == destination(tx, &l.provider_id)? => outcome,
                _ => SessionRemoval::Retained,
            };
            tell(tx, job.workspace()?, &l, job.job.created_at, outcome)?;
            Ok(outcome)
        })?;
        if matches!(attempt, Attempt::Failed) {
            return Err(unconfirmed());
        }
        Ok(Outcome::Done(json!({"history": outcome})))
    }
}
pub(crate) fn register(s: &mut Setup) {
    s.job(JOB, Leave);
}
