//! Prepare a shorter, same-account replay without opening a program or sending
//! a prompt. Only positions travel with the reading. The transcript remains the
//! sole source of words, file revisions and speaker boundaries at turn open.
use super::{background, choice_for, deferred, fits, idle, policy, reading_route};
use crate::{
    agent::{self, AgentState},
    context::{self, Session, tokens},
    conversation::{self, ConversationState},
    forget, message,
    run::{self, Run, RunKind},
    session::Origin,
    types::{Part, Sender},
};
use chausar_kernel::{
    Actor, JobCtx, JobHandler, MINUTE, NewJob, Outcome, Result, Setup, Tx, base, hold, job,
};
use chausar_providers::{ProviderHub, Resolved};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const JOB: &str = "agents.prepare_replay";
const OMITTED: &str = "\n[Middle of earlier reply omitted. Use messages.search for the original.]\n";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Source {
    run: String,
    binding: String,
    mark: i64,
    seen: i64,
    policy: policy::ContextPolicy,
}

fn binding(db: &Connection, run: &Run, client: &Resolved, s: &Session) -> Result<Option<String>> {
    let Some(id) = &s.id else { return Ok(None) };
    if s.compact_next || s.reading_route.as_deref() != Some(&reading_route(client)) {
        return Ok(None);
    }
    let chat = conversation::in_workspace(db, &run.workspace_id, &run.conversation_id)?;
    let origin = Origin::capture(db, client, Some((&chat.id, &run.agent_id, id)))?;
    // ACP often has no account label. For a local transcript cut only,
    // require the connection recorded at turn start, including its setup
    // and sign-in revision. This never authorizes provider-side deletion.
    let account = match origin.verified(db)? {
        Some(account) => account,
        None if client.runtime.unattributed_tool_steps() => {
            let Some(current) = crate::session::destination(db, &client.provider_id)? else {
                return Ok(None);
            };
            if s.connection.as_ref() != Some(&current)
                || !db.prepare_cached(
                    "SELECT 1 FROM providers WHERE id=? AND kind='program' AND coalesce(trim(account),'')=''
                     AND coalesce(setup->>'$.client_id','')=?",
                )?.exists(params![client.provider_id, client.client_id])?
            {
                return Ok(None);
            }
            current
        }
        None => return Ok(None),
    };
    let values = json!([idle::revision(db, &chat, client)?, account, id, s.seen_upto, s.used, s.window]);
    Ok(Some(hex::encode(Sha256::digest(values.to_string()))))
}

pub(super) fn consider(tx: &Tx, run: &Run, client: &Resolved) -> Result<()> {
    let ws = &run.workspace_id;
    let policy = policy::effective(tx, ws, client)?;
    let s = context::session(tx, &run.conversation_id, &run.agent_id, &client.provider_id)?;
    if !policy.at_pressure(s.used, s.window)
        || conversation::last_seq(tx, &run.conversation_id)? != s.seen_upto
    {
        return Ok(());
    }
    let Some(binding) = binding(tx, run, client, &s)? else { return Ok(()) };
    let source = Source { run: run.id.clone(), binding, seen: s.seen_upto, mark: forget::mark(tx)?, policy };
    tx.enqueue(
        NewJob::new(ws, JOB, json!(source))
            .at(tx.now + MINUTE)
            .lane(format!("{JOB}:{ws}"))
            .dedupe(format!("{JOB}:{}", run.id))
            .priority(-5),
    )?;
    Ok(())
}

impl Source {
    fn matches(&self, db: &Connection, run: &Run, client: &Resolved, s: &Session) -> Result<bool> {
        let (ws, id) = (&run.workspace_id, &run.conversation_id);
        Ok(binding(db, run, client, s)?.as_ref() == Some(&self.binding)
            && policy::effective(db, ws, client)? == self.policy
            && deferred::pending(db, id)?.is_none()
            && !forget::since(db, ws, self.mark)?
            && !conversation::history_changed_since(db, id, self.mark)?
            && !db
                .prepare_cached(
                    "SELECT 1 FROM events WHERE seq>?1 AND (
                    (topic='settings' AND entity_id IN (?2, ?5))
                 OR (topic='workspaces' AND entity_id=?3 AND kind='updated')
                 OR (topic='messages' AND data->>'$.conversation_id'=?4 AND kind='updated')
                 OR (topic='conversations' AND entity_id=?4 AND kind IN
                     ('context_compacted','context_compaction_requested','state')))",
                )?
                .exists(params![self.mark, policy::SERVER, ws, id, policy::provider_key(ws, client)])?)
    }

    fn idle(&self, db: &Connection, hub: &ProviderHub, run: &Run) -> Result<Option<(Resolved, Session)>> {
        let (ws, id) = (&run.workspace_id, &run.conversation_id);
        let chat = conversation::in_workspace(db, ws, id)?;
        let a = agent::in_workspace(db, ws, &run.agent_id)?;
        if !background::eligible(run)
            || base::workspace(db, ws)?.state != base::WorkspaceState::Active
            || hold::is_held(db, ws)?
            || !conversation::direct_context(db, &chat)?
            || chat.state != ConversationState::Open
            || chat.parent_id.is_some()
            || chat.origin == "history_import"
            || chat.agent_ids != [a.id.as_str()]
            || chat.next_ai.is_some()
            || conversation::context_busy(db, &chat)?
            || super::needs_continuity(db, id)?
            || conversation::last_seq(db, id)? != self.seen
            || a.hidden
            || a.state != AgentState::Active
            || !fits(&a.profile.budget)
            || choice_for(db, hub, &chat, &a)? != run.choice
        {
            return Ok(None);
        }
        let Ok(client) = hub.resolve_in(db, ws, &run.choice) else { return Ok(None) };
        let s = context::session(db, id, &a.id, &client.provider_id)?;
        Ok((client.runtime.accepts_saved_session() && self.matches(db, run, &client, &s)?)
            .then_some((client, s)))
    }
}

/// A character-safe cut in an older, plain answer. Never shorten an owner
/// message, the latest exchange, a pinned answer or a tool result.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Replay {
    source: Source,
    cuts: Vec<(i64, usize, usize)>,
    tokens: usize,
}

impl Replay {
    fn prepare(db: &Connection, source: Source, run: &Run, s: &Session) -> Result<Option<Self>> {
        let id = &run.conversation_id;
        let (upto, summary): (i64, Option<String>) =
            db.query_row("SELECT summary_upto,summary FROM conversations WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let floor = message::context_floor(db, id)?;
        let (upto, summary) = if upto < floor { (floor, None) } else { (upto, summary) };
        // Bound decoding before loading any tool output or attachment metadata.
        if !db
            .prepare_cached(
                "SELECT 1 FROM messages m JOIN message_parts p ON m.id=p.message_id
             WHERE m.conversation_id=?1 AND m.seq>?2 AND m.seq<=?3
             GROUP BY m.conversation_id HAVING count(*) <= 1200
             AND sum(length(cast(p.body AS BLOB))) <= 2000000",
            )?
            .exists(params![id, upto, source.seen])?
        {
            return Ok(None);
        }
        let history = message::range(db, id, upto, source.seen, 401)?;
        let Some(last) = history.last() else { return Ok(None) };
        if history.len() > 400 || last.run_id.as_ref() != Some(&run.id) || last.seq != source.seen {
            return Ok(None);
        }
        let mut size = summary.as_deref().map_or(0, |text| tokens(text) + 2_100);
        let mut cuts = vec![];
        let mut saved = 0;
        for m in &history {
            if m.state != message::MessageState::Complete || m.edited_at.is_some() {
                return Ok(None);
            }
            let mine = m.sender.agent_id() == Some(&run.agent_id);
            if mine {
                if m.provenance != last.provenance || m.parts.iter().any(|p| !matches!(p, Part::Text { .. }))
                {
                    return Ok(None);
                }
            } else if m.sender != Sender::Owner
                || m.parts.iter().any(|p| !matches!(p, Part::Text { .. } | Part::File { .. }))
            {
                return Ok(None);
            }
            let text = context::history_text(db, m, mine, false, false);
            size += tokens(&text) + 16;
            // A long chat can consist entirely of medium-sized answers.
            // Keep at least a quarter at either end for those shorter replies.
            if mine && !m.pinned && m.run_id != last.run_id && tokens(&text) > 256 {
                let edge = (text.len() / 4).min(768);
                let start = text.ceil_char_boundary(edge);
                let end = text.floor_char_boundary(text.len() - edge);
                let saving = tokens(&text[start..end]).saturating_sub(tokens(OMITTED));
                saved += saving;
                size -= saving;
                cuts.push((m.seq, start, end));
            }
        }
        // Reserve at least half of the measured window for instructions, tools,
        // the next request and the reply. Small savings don't justify a handoff.
        if saved < 1_024 || size > source.policy.history_tokens || size as u64 > s.window / 2 {
            return Ok(None);
        }
        Ok(Some(Self { source, cuts, tokens: size }))
    }

    pub(crate) fn shorten(&self, seq: i64, text: &mut String) {
        if let Ok(index) = self.cuts.binary_search_by_key(&seq, |cut| cut.0) {
            let (_, start, end) = self.cuts[index];
            if text.get(start..end).is_some() {
                text.replace_range(start..end, OMITTED);
            }
        }
    }
}

struct Prepare;

#[async_trait::async_trait]
impl JobHandler for Prepare {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let source: Source = job.payload()?;
        let Some(hub) = job.k.ext::<ProviderHub>() else { return Outcome::done() };
        let Ok(run) = job.read(|db| run::in_workspace(db, job.workspace()?, &source.run)) else {
            return Outcome::done();
        };
        let Some(plan) = job.read(|db| {
            let Some((_, s)) = source.idle(db, &hub, &run)? else { return Ok(None) };
            Replay::prepare(db, source, &run, &s)
        })?
        else {
            return Outcome::done();
        };
        job.write(|tx| {
            if job.cancel.is_cancelled() || job::get(tx, &job.job.id)?.state != job::JobState::Running {
                return Ok(());
            }
            if let Some((r, _)) = plan.source.idle(tx, &hub, &run)? {
                tx.execute(
                    "UPDATE agent_sessions SET usage=json_set(usage,'$.prepared_replay',json(?))
                     WHERE conversation_id=? AND agent_id=? AND provider_id=?",
                    params![serde_json::to_string(&plan)?, run.conversation_id, run.agent_id, r.provider_id],
                )?;
            }
            Ok(())
        })?;
        Outcome::done()
    }
}

pub(super) fn prepared(db: &Connection, run: &Run, client: &Resolved, s: &Session) -> Result<Option<Replay>> {
    let encoded: Option<String> = db.query_row(
        "SELECT usage->>'$.prepared_replay' FROM agent_sessions
         WHERE conversation_id=? AND agent_id=? AND provider_id=?",
        params![run.conversation_id, run.agent_id, client.provider_id],
        |r| r.get(0),
    )?;
    let Some(plan) = encoded.and_then(|v| serde_json::from_str(&v).ok()) else { return Ok(None) };
    Ok(usable(db, run, client, s, &plan)?.then_some(plan))
}

// Recheck under the lock that numbers the fresh turn. Leave the old session
// bound until the ordinary turn saves a replacement, including on cancellation.
pub(crate) fn open(tx: &Tx, run: &Run, client: &Resolved, mut s: Session, now: &Session) -> Result<Session> {
    if let Some(plan) = s.replay.take()
        && usable(tx, run, client, now, &plan)?
    {
        // Consume the plan with the turn number. Even a cancellation before
        // the first provider event must not leave the same pressure armed.
        tx.execute(
            "UPDATE agent_sessions SET usage=json_remove(usage,'$.prepared_replay','$.context_tokens')
             WHERE conversation_id=? AND agent_id=? AND provider_id=?",
            params![run.conversation_id, run.agent_id, client.provider_id],
        )?;
        return Ok(Session { replay: Some(plan), ..Session::default() });
    }
    Ok(s)
}

fn usable(db: &Connection, run: &Run, client: &Resolved, s: &Session, plan: &Replay) -> Result<bool> {
    Ok(run.kind == RunKind::Chat
        && run.actor == Actor::Owner
        && run.task_id.is_none()
        && run.parent_run_id.is_none()
        && run.turn == 0
        && run.tried.is_empty()
        && s.id.is_some()
        && client.runtime.accepts_saved_session()
        && plan.source.matches(db, run, client, s)?
        && !super::another_turn(db, run)?
        && !super::needs_continuity(db, &run.conversation_id)?
        && !db
            .prepare_cached(
                "SELECT 1 FROM messages WHERE conversation_id=?1 AND seq>?2 AND
             (sender<>'owner' OR NOT EXISTS (SELECT 1 FROM run_inputs i
                 WHERE i.run_id=?3 AND i.kind='message' AND i.ref=messages.id AND i.turn IS NULL))",
            )?
            .exists(params![run.conversation_id, s.seen_upto, run.id])?
        && !plan.source.policy.at_pressure(
            (plan.tokens as u64).saturating_add(super::unseen_tokens(db, &run.conversation_id, s.seen_upto)?),
            s.window,
        ))
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, Prepare);
}
