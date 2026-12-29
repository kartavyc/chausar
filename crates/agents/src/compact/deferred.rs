//! The composer command owns a durable request. The ordinary compact flag
//! still belongs to the next fresh reply on its connection.

use super::{
    COMPACT_DESCRIPTION, Compacted, SummaryPlan, brain, choice_for, context, idle, needs_continuity, prepare,
    reading_route, summary_budget, summary_text,
};
use crate::{access, agent, conversation, forget, queue::owner_origin, run::flow};
use chausar_kernel::job::{self, JobState};
use chausar_kernel::{
    Actor, Code, Ctx, Dispatch, Error, Event, JobCtx, JobHandler, Kernel, MINUTE, NewEvent, NewJob, Outcome,
    Result, Role, Setup, Subscriber, Tx,
};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

const JOB: &str = "agents.compact_chat";
const NO_HISTORY: &str = "There is no more history to shorten.";
const CHANGED: &str = "The chat changed while it was being shortened. Try again.";

#[derive(Clone, Deserialize, Serialize)]
struct Request {
    chat: String,
    agent: String,
    actor: Actor,
    device: Option<String>,
    route: String,
    mark: i64,
    // The meter offered a separate text summary. Never silently switch that
    // request to an in-place operation on a live provider session.
    #[serde(default)]
    idle_revision: Option<String>,
}

enum Work {
    Handoff(SummaryPlan),
    Native { session: String, seen: i64 },
}

fn prepare_work(db: &Connection, request: &Request, client: &Resolved) -> Result<Option<Work>> {
    let saved = context::session(db, &request.chat, &request.agent, &client.provider_id)?;
    let measured = saved.reading_route.as_deref() == Some(request.route.as_str());
    let window = if measured { saved.window } else { 0 };
    if let Some(plan) = prepare(db, &request.chat, None, 0, summary_budget(window))? {
        return Ok(Some(Work::Handoff(plan)));
    }
    if request.idle_revision.is_some() {
        return Ok(None);
    }
    let caps = client.runtime.capabilities();
    Ok(saved
        .id
        .filter(|_| {
            caps.sessions
                && caps.compact
                && (measured || saved.reading_route.is_none())
                && (request.actor == Actor::Owner || saved.shared_memory_only)
        })
        .map(|session| Work::Native { session, seen: saved.seen_upto }))
}

fn key(chat: &str) -> String {
    format!("{JOB}:{chat}")
}

pub(super) fn pending(db: &Connection, chat: &str) -> Result<Option<(String, i64)>> {
    Ok(db.query_row(
        "SELECT id, payload->>'$.mark' FROM jobs WHERE dedupe=? AND state IN ('queued','running','waiting')",
        [key(chat)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?)
}

fn replying(db: &Connection, chat: &str, mark: i64) -> Result<bool> {
    // An approval or tool continuation keeps its place. A fresh queued run or
    // a queued message can wait without becoming part of the compact request.
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM runs r WHERE r.conversation_id=?1 AND
         (r.turn_open=1 OR r.state IN ('working','checking','waiting','blocked') OR
          (r.state='queued' AND (r.turn>0 OR EXISTS(SELECT 1 FROM events e WHERE e.entity_id=r.id
           AND e.topic='runs' AND e.kind='created' AND e.seq<=?2))))",
        )?
        .exists(params![chat, mark])?)
}

pub(crate) fn takes_floor(db: &Connection, chat: &str) -> Result<bool> {
    let Some((_, mark)) = pending(db, chat)? else { return Ok(false) };
    Ok(!replying(db, chat, mark)?)
}

pub(crate) fn wake(tx: &Tx, chat: &str) -> Result<()> {
    tx.wake_jobs(&key(chat))?;
    Ok(())
}

pub(crate) fn stop(tx: &Tx, chat: &str) -> Result<()> {
    if let Some((id, _)) = pending(tx, chat)? {
        tx.cancel_job(&id, "asked to stop")?;
    }
    Ok(())
}

fn hub(c: &Ctx) -> Result<Arc<ProviderHub>> {
    c.k.ext::<ProviderHub>().ok_or_else(|| Error::missing("provider", "No AI provider is set up."))
}

impl Request {
    fn actor_is_current(&self, tx: &Tx, ws: &str) -> Result<bool> {
        match &self.actor {
            Actor::Owner => match &self.device {
                Some(device) => owner_origin::device_is_current(tx, device),
                None => Ok(true),
            },
            Actor::Person { device_id, role: Role::Member } => Ok(tx.member_can_write(device_id, ws)?
                && access::may_write(tx, ws, std::slice::from_ref(device_id), &self.chat)?),
            _ => Ok(false),
        }
    }

    fn current(&self, tx: &Tx, ws: &str, hub: &ProviderHub) -> Result<Resolved> {
        let chat = conversation::in_workspace(tx, ws, &self.chat)?;
        if chat.state != conversation::ConversationState::Open
            || chat.agent_ids != [self.agent.as_str()]
            || !conversation::direct_context(tx, &chat)?
            || !self.actor_is_current(tx, ws)?
            || chausar_kernel::base::workspace(tx, ws)?.state != chausar_kernel::base::WorkspaceState::Active
            || chausar_kernel::hold::is_held(tx, ws)?
            || forget::since(tx, ws, self.mark)?
            || conversation::history_changed_since(tx, &chat.id, self.mark)?
            || tx
                .prepare_cached(
                    "SELECT 1 FROM events WHERE seq>? AND topic='conversations' AND entity_id=?
                 AND kind='state' AND data->>'$.event' IN ('pause','archive')",
                )?
                .exists(params![self.mark, chat.id])?
        {
            return Err(Error::conflict(CHANGED));
        }
        let a = agent::in_workspace(tx, ws, &self.agent)?;
        let choice = choice_for(tx, hub, &chat, &a)?;
        let client = hub.resolve_in(tx, ws, &choice)?;
        if a.state != agent::AgentState::Active || reading_route(&client) != self.route {
            return Err(Error::conflict(CHANGED));
        }
        if let Some(seen) = self.idle_revision.as_deref() {
            idle::check(Some(seen), &idle::revision(tx, &chat, &client)?)?;
        }
        Ok(client)
    }

    fn check_dispatch(&self, tx: &Tx, job: &JobCtx, hub: &ProviderHub, last: i64) -> Result<()> {
        if job.cancel.is_cancelled() || job::get(tx, &job.job.id)?.state != JobState::Running {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        self.current(tx, job.workspace()?, hub)?;
        if replying(tx, &self.chat, self.mark)?
            || needs_continuity(tx, &self.chat)?
            || conversation::last_seq(tx, &self.chat)? != last
        {
            return Err(Error::conflict(CHANGED));
        }
        Ok(())
    }
}

pub(super) fn request(c: &Ctx, tx: &Tx, ws: &str, id: &str, revision: Option<&str>) -> Result<Compacted> {
    let chat = conversation::in_workspace(tx, ws, id)?;
    access::check_chat(tx, ws, &access::caller(tx), id)?;
    if chat.state != conversation::ConversationState::Open || !conversation::direct_context(tx, &chat)? {
        return Err(Error::invalid("Choose a one-to-one conversation to shorten."));
    }
    let [a] = chat.agent_ids.as_slice() else {
        return Err(Error::invalid("Choose a one-to-one conversation to shorten."));
    };
    if c.approval().is_some()
        || (c.actor == Actor::Owner && !c.is_host_owner() && c.authenticated_device().is_none())
    {
        return Err(chausar_kernel::people::nothing_here());
    }
    let hub = hub(c)?;
    let a = agent::in_workspace(tx, ws, a)?;
    let client = hub.resolve_in(tx, ws, &choice_for(tx, &hub, &chat, &a)?)?;
    if idle::paused(tx, id)? {
        return Err(Error::conflict(idle::BUSY));
    }
    let request = Request {
        idle_revision: revision.map(str::to_owned),
        chat: id.into(),
        agent: a.id,
        actor: c.actor.clone(),
        device: c.authenticated_device().map(str::to_owned),
        route: reading_route(&client),
        mark: forget::mark(tx)?,
    };
    request.current(tx, ws, &hub)?;
    if pending(tx, id)?.is_some() {
        return Ok(Compacted { queued: true, note: COMPACT_DESCRIPTION.into() });
    }
    if !replying(tx, id, request.mark)? && prepare_work(tx, &request, &client)?.is_none() {
        return Ok(Compacted { queued: false, note: NO_HISTORY.into() });
    }
    tx.enqueue(NewJob::new(ws, JOB, json!(request)).dedupe(key(id)).attempts(1))?;
    tx.emit(NewEvent::new(ws, "conversations", "context_compaction_requested", id, json!({})))?;
    Ok(Compacted { queued: true, note: COMPACT_DESCRIPTION.into() })
}

struct CompactChat;

#[async_trait::async_trait]
impl JobHandler for CompactChat {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let request: Request = job.payload()?;
        let ws = job.workspace()?;
        let hub = hub(&job)?;
        let completed = job.read(|db| {
            Ok(db
                .prepare_cached(
                    "SELECT 1 FROM events WHERE topic='conversations' AND entity_id=? AND seq>?
             AND kind='context_compacted' AND data->>'$.job'=?",
                )?
                .exists(params![request.chat, request.mark, job.job.id])?)
        })?;
        if completed {
            return Outcome::done();
        }
        let Some((client, work, last)) = job.write(|tx| {
            let client = request.current(tx, ws, &hub)?;
            if replying(tx, &request.chat, request.mark)? {
                return Ok(None);
            }
            if needs_continuity(tx, &request.chat)? {
                return Err(Error::conflict(
                    "Wait for replies and queued messages before shortening this chat.",
                ));
            }
            let work = prepare_work(tx, &request, &client)?.ok_or_else(|| Error::conflict(NO_HISTORY))?;
            Ok(Some((client, work, conversation::last_seq(tx, &request.chat)?)))
        })?
        else {
            // Turn completion wakes this immediately. Also recheck an outstanding
            // request if its chat or authority changed without ending a run.
            return Ok(Outcome::Wait { key: key(&request.chat), until: Some(job.k.now() + MINUTE) });
        };

        // A restart may retry an undispatched command. A dispatch with a lost
        // response must never make a second provider request.
        let dispatch = job.ctx.clone().with_actor(request.actor.clone());
        let check = Arc::new({
            let (job, request, hub) = (job.clone(), request.clone(), hub.clone());
            move || job.write(|tx| request.check_dispatch(tx, &job, &hub, last))
        });
        let receipt = dispatch
            .external(
                JOB,
                &job.job.id,
                "Shorten a conversation now",
                json!({"conversation_id": request.chat}),
                || async {
                    if let Err(e) = check() {
                        return Dispatch::Rejected(e);
                    }
                    let save = |tx: &Tx| request.check_dispatch(tx, &job, &hub, last);
                    let outcome = match work {
                        Work::Handoff(plan) => {
                            handoff(&job, &dispatch, &request, client, plan, check, save).await
                        }
                        Work::Native { session, seen } => {
                            native(&job, &request, client, &session, seen, save).await
                        }
                    };
                    match outcome {
                        Err(error)
                            if matches!(
                                error.code,
                                Code::Unavailable | Code::Timeout | Code::Uncertain | Code::Cancelled
                            ) =>
                        {
                            Dispatch::Unknown(error.message)
                        }
                        // An unusable result still settles this provider attempt.
                        outcome => Dispatch::Confirmed(json!(outcome.err().map(|error| Error {
                            detail: None,
                            data: None,
                            ..error
                        }))),
                    }
                },
            )
            .await?;
        if let Some(error) = serde_json::from_value::<Option<Error>>(receipt.response.unwrap_or_default())? {
            return Err(error);
        }
        Outcome::done()
    }
}

async fn handoff(
    job: &JobCtx,
    dispatch: &Ctx,
    request: &Request,
    client: Resolved,
    plan: SummaryPlan,
    check: chausar_providers::runtime::PromptGuard,
    save: impl Fn(&Tx) -> Result<()>,
) -> Result<()> {
    let ws = job.workspace()?;
    let think = plan.request(&Choice::default(), Some(&request.agent), &job.job.id);
    let thought = brain::text_on_guarded(dispatch, think, client, Some(check)).await?;
    let summary = summary_text(&thought.text)?;
    job.write(|tx| {
        save(tx)?;
        if !plan.save(tx, ws, &request.chat, &summary)? {
            return Err(Error::conflict(CHANGED));
        }
        tx.execute(
            "UPDATE agent_sessions SET session=NULL,seen_upto=0,usage=json_remove(usage,'$.context_tokens') WHERE conversation_id=?",
            [&request.chat],
        )?;
        compacted(tx, ws, request, job)
    })
}

async fn native(
    job: &JobCtx,
    request: &Request,
    client: Resolved,
    session: &str,
    seen: i64,
    check: impl Fn(&Tx) -> Result<()>,
) -> Result<()> {
    let ws = job.workspace()?;
    // An in-place request may still be running at the provider after a lost
    // response or cancellation. Keep its copy on record, but fence off reuse
    // until the provider confirms which session is safe to continue with.
    let origin = job.write(|tx| {
        check(tx)?;
        let detached = tx.execute(
            "UPDATE agent_sessions SET session=NULL,usage=json_remove(usage,'$.context_tokens')
             WHERE conversation_id=? AND agent_id=? AND provider_id=? AND session=? AND seen_upto=?",
            params![request.chat, request.agent, client.provider_id, session, seen],
        )?;
        if detached != 1 {
            return Err(Error::conflict(CHANGED));
        }
        crate::session::Origin::capture(tx, &client, Some((&request.chat, &request.agent, session)))
    })?;
    let updated = tokio::select! {
        biased;
        _ = job.cancel.cancelled() => return Err(Error::new(Code::Cancelled, "Stopped.")),
        result = client.runtime.compact(session) => result?,
    };
    let restored = job.write(|tx| {
        if check(tx).is_ok()
            && tx.execute(
                "UPDATE agent_sessions SET session=?,updated_at=?,
             usage=json_set(json_remove(usage,'$.prepared_replay'),'$.native_shortened',?)
             WHERE conversation_id=? AND agent_id=? AND provider_id=? AND session IS NULL AND seen_upto=?",
                params![
                    updated.as_deref().unwrap_or(session),
                    tx.now,
                    updated.is_some(),
                    request.chat,
                    request.agent,
                    client.provider_id,
                    seen
                ],
            )? == 1
        {
            if updated.is_some() {
                compacted(tx, ws, request, job)?;
            }
            return Ok(true);
        }
        if let Some(new) = updated.as_deref().filter(|new| *new != session) {
            origin.leave(tx, ws, new, Some(&request.chat))?;
        }
        Ok(false)
    })?;
    if !restored {
        return Err(Error::conflict(CHANGED));
    }
    if updated.is_none() {
        return Err(Error::conflict(NO_HISTORY));
    }
    Ok(())
}

fn compacted(tx: &Tx, ws: &str, request: &Request, job: &JobCtx) -> Result<()> {
    tx.emit(NewEvent::new(
        ws,
        "conversations",
        "context_compacted",
        &request.chat,
        json!({"job": job.job.id}),
    ))?;
    Ok(())
}

struct Released;

#[async_trait::async_trait]
impl Subscriber for Released {
    async fn on_event(&self, k: &Kernel, event: &Event) -> Result<()> {
        if event.kind != "state"
            || !matches!(event.data["to"].as_str(), Some("done" | "failed" | "cancelled"))
        {
            return Ok(());
        }
        let ours = k.db().read(|db| {
            Ok(db
                .prepare_cached("SELECT 1 FROM jobs WHERE id=? AND kind=?")?
                .exists(params![event.entity_id, JOB])?)
        })?;
        if !ours {
            return Ok(());
        }
        k.db().write(|tx| {
            let job = match job::get(tx, &event.entity_id) {
                Err(e) if e.code == Code::NotFound => return Ok(()),
                job => job?,
            };
            if event.data["to"].as_str() != Some(job.state.as_str()) {
                return Ok(());
            }
            let request: Request = serde_json::from_value(job.payload)?;
            let Some(ws) = job.workspace_id.as_deref() else { return Ok(()) };
            if conversation::in_workspace(tx, ws, &request.chat).is_err() {
                return Ok(());
            }
            if !tx
                .prepare_cached(
                    "SELECT 1 FROM events WHERE seq>? AND topic='conversations' AND entity_id=?
                 AND kind='context_compaction_finished' AND data->>'$.transition'=?",
                )?
                .exists(params![request.mark, request.chat, event.seq])?
            {
                let failed = job.state == JobState::Failed && request.actor_is_current(tx, ws)?;
                tx.emit(NewEvent::new(
                    ws,
                    "conversations",
                    "context_compaction_finished",
                    &request.chat,
                    json!({
                        "transition": event.seq,
                        "done": job.state == JobState::Done,
                        "failed": failed,
                        "no_history": failed && job.error.is_some_and(|error| error.message == NO_HISTORY),
                    }),
                ))?;
            }
            flow::next(tx, &request.chat)
        })
    }
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, CompactChat);
    s.subscribe(JOB, &["jobs"], Released);
}
