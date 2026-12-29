//! Repair a missing final message, never replay the request. Only one direct
//! human request, with a local receipt from the actual turn/start, qualifies.
use super::{Run, RunEvent, RunKind, RunMachine, flow, get, holds, live, write};
use crate::message::{self, MessageEvent, NewMessage};
use crate::types::{Part, Provenance, Sender};
use chausar_kernel::{Actor, Code, Error, Kernel, Result, Role, Tx, hold};
use chausar_providers::ProviderHub;
use chausar_providers::codex::recovery::{Accepted, Access, History, Reply};
use chausar_providers::runtime::DispatchGuard;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Origin {
    access: Access,
    owner: String,
    message: String,
    revision: String,
    upto: i64,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Receipt {
    origin: Origin,
    accepted: Accepted,
}

/// Take the same snapshot before dispatch, on acceptance, before reading
/// local history and inside the transaction which publishes the reply.
fn origin(k: &Kernel, tx: &Tx, run: &Run, provider: &str) -> Result<Option<Origin>> {
    if run.kind != RunKind::Chat
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.goal.is_some()
        || run.output_schema.is_some()
        || run.stuck.is_some()
        || !run.waiting.is_empty()
        || run.plan_gate.is_some()
        || run.result.is_some()
        || !holds(tx, &run.id, run.turn)?
        || hold::is_held(tx, &run.workspace_id)?
    {
        return Ok(None);
    }
    let device = match &run.actor {
        Actor::Owner => None,
        Actor::Person { device_id, role: Role::Member }
            if tx.member_can_write(device_id, &run.workspace_id)? =>
        {
            Some(device_id)
        }
        _ => return Ok(None),
    };
    let Some(access) =
        k.ext::<ProviderHub>().and_then(|h| h.codex_access(k, tx, &run.workspace_id, provider))
    else {
        return Ok(None);
    };
    let row: Option<(String, i64, i64, String)> = tx
        .query_row(
            "SELECT m.id,m.seq,i.id,i.text FROM runs r JOIN run_inputs i ON i.run_id=r.id
         JOIN messages m ON m.id=i.ref JOIN conversations c ON c.id=m.conversation_id
         JOIN agents a ON a.id=r.agent_id
         WHERE r.id=?1 AND r.codex_provider=?2 AND i.kind='message' AND i.turn=r.turn
         AND m.state='complete' AND m.edited_at IS NULL AND m.text=i.text AND m.agent_id IS NULL
         AND ((?3 IS NULL AND m.sender='owner' AND m.device_id IS NULL)
              OR (m.sender='person' AND m.device_id=?3))
         AND c.id=r.conversation_id AND c.kind='direct' AND c.state='open' AND c.origin<>'history_import'
         AND c.workspace_id=r.workspace_id AND m.workspace_id=r.workspace_id
         AND a.workspace_id=r.workspace_id AND a.state='active' AND NOT a.hidden
         AND (SELECT count(*) FROM conversation_agents WHERE conversation_id=c.id)=1
         AND EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id=a.id)
         AND NOT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=r.id AND id<>i.id)
         AND NOT EXISTS(SELECT 1 FROM run_calls WHERE run_id=r.id AND state IN ('started','lost','asked'))
         AND NOT EXISTS(SELECT 1 FROM messages WHERE conversation_id=c.id AND seq>m.seq
             AND sender<>'chausar' AND (run_id IS NOT r.id OR turn IS NOT r.turn))
         AND NOT EXISTS(SELECT 1 FROM messages WHERE run_id=r.id AND turn=r.turn
             AND (workspace_id<>r.workspace_id OR conversation_id<>c.id OR sender<>'agent'
                  OR agent_id IS NOT a.id OR provider IS NOT ?2 OR edited_at IS NOT NULL
                  OR (reply_to IS NOT NULL AND reply_to<>m.id)))",
            params![run.id, provider, device],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((message, upto, input, text)) = row else { return Ok(None) };
    if !matches!(message::parts(tx, &message)?.as_slice(), [Part::Text { text: t }] if t == &text) {
        return Ok(None);
    }
    let scope = (&run.workspace_id, &run.conversation_id, &run.agent_id, &run.actor);
    let owner = hex::encode(Sha256::digest(serde_json::to_vec(&scope)?));
    let evidence = (&run.id, run.turn, &run.choice, input, text);
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&evidence)?));
    Ok(Some(Origin { access, owner, message, revision, upto }))
}

pub(super) fn open(k: &Kernel, tx: &Tx, run: &Run, provider: &str) -> Result<Option<Origin>> {
    if run.kind != RunKind::Chat || !k.ext::<ProviderHub>().is_some_and(|h| h.is_codex(provider)) {
        return Ok(None);
    }
    tx.execute("UPDATE runs SET codex_provider=? WHERE id=?", [provider, &run.id])?;
    origin(k, tx, run, provider)
}

fn saved(tx: &Tx, run: &Run, provider: &str) -> Result<Option<Receipt>> {
    let raw: Option<String> = tx
        .query_row(
            "SELECT codex_turn FROM agent_sessions WHERE conversation_id=? AND agent_id=? AND provider_id=?",
            [&run.conversation_id, &run.agent_id, provider],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(raw.and_then(|v| serde_json::from_str(&v).ok()))
}

pub(super) fn remember(
    k: &Kernel,
    run: &Run,
    provider: &str,
    before: Origin,
    accepted: Accepted,
) -> Result<()> {
    k.db().write(|tx| {
        if !holds(tx, &run.id, run.turn)?
            || origin(k, tx, &get(tx, &run.id)?, provider)?.as_ref() != Some(&before)
        {
            return Ok(());
        }
        // An old, unbound session cannot acquire an owner merely by being resumed.
        if !accepted.fresh
            && !saved(tx, run, provider)?.is_some_and(|old| {
                old.origin.access == before.access
                    && old.origin.owner == before.owner
                    && accepted.continues(&old.accepted)
            })
        {
            return Ok(());
        }
        let receipt = Receipt { origin: before, accepted };
        let raw = serde_json::to_string(&receipt)?;
        tx.execute(
            "UPDATE agent_sessions SET codex_turn=? WHERE conversation_id=? AND agent_id=?
             AND provider_id=? AND session=?",
            params![raw, run.conversation_id, run.agent_id, provider, receipt.accepted.session],
        )?;
        Ok(())
    })
}

fn candidate(k: &Kernel, tx: &Tx, run: &Run, provider: &str) -> Result<Option<Receipt>> {
    // Transcript repair cannot recover a private draft or authorize publication.
    if !holds(tx, &run.id, run.turn)? || super::deliverables::requested(tx, &run.id)? {
        return Ok(None);
    }
    let now = get(tx, &run.id)?;
    let Some(receipt) = saved(tx, &now, provider)? else { return Ok(None) };
    if !crate::access::run_is_allowed(tx, &now)?
        || origin(k, tx, &now, provider)?.as_ref() != Some(&receipt.origin)
    {
        return Ok(None);
    }
    // The suffix changes with developer instructions. Compare ownership by
    // thread, but require the complete session mark on this particular row.
    // Detaching an unverified sibling must not make an ambiguous thread
    // look unique to the next job. History can veto ownership, never grant it.
    let unique: bool = tx.query_row(
        "SELECT count(*)=1 AND coalesce(max(conversation_id=?1 AND agent_id=?2 AND provider_id=?3 AND session=?4),0)
         AND NOT EXISTS(SELECT 1 FROM agent_session_history
             WHERE session_key IN (?5,?5||'@chausar')
             AND (conversation_id<>?1 OR agent_id<>?2 OR provider_id<>?3))
         FROM agent_sessions WHERE session IN (?5,?5||'@chausar')
           OR instr(session,?5||'@chausar#')=1 OR instr(session,?5||'#')=1",
        params![now.conversation_id, now.agent_id, provider, receipt.accepted.session, receipt.accepted.thread()],
        |r| r.get(0)
    )?;
    Ok(unique.then_some(receipt))
}

/// Jobs still enter through the ordinary run driver, including its holds,
/// access checks and duplicate-kick protection. Only the reader is shared.
#[derive(Default)]
pub(super) struct Boot {
    pending: Mutex<Pending>,
}

type Pending = HashMap<(String, u32), Option<Arc<History>>>;

impl Boot {
    pub(super) fn group(&self, k: &Kernel) -> Result<()> {
        let Some(hub) = k.ext::<ProviderHub>() else { return Ok(()) };
        let groups = k.db().write(|tx| {
            let mut q = tx.prepare(
                "SELECT id,turn,codex_provider,workspace_id FROM runs WHERE state='working' AND turn_open=1
                 AND kind='chat' AND codex_provider<>''",
            )?;
            let mut accounts = HashMap::new();
            let mut pending = HashMap::new();
            let mut rows = q.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(2)?;
                let workspace: String = row.get(3)?;
                // An account that was ineligible at startup cannot qualify
                // merely because a concurrent health check refreshed it.
                let reader = hub.codex_access(k, tx, &workspace, &id).and_then(|_| {
                    accounts.entry(id).or_insert_with_key(|id| hub.codex_history(id).map(Arc::new)).clone()
                });
                pending.insert((row.get(0)?, row.get(1)?), reader);
            }
            Ok(pending)
        })?;
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = groups;
        Ok(())
    }

    fn reader(k: &Kernel, run: &Run, provider: &str) -> Option<Arc<History>> {
        if let Some(live) = k.ext::<live::Live>() {
            let mut pending = live.codex.pending.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(reader) = pending.remove(&(run.id.clone(), run.turn)) {
                // A missing account at startup cannot be replaced later.
                return reader;
            }
        }
        // A lost stream during ordinary operation has no startup group.
        k.ext::<ProviderHub>()?.codex_history(provider).map(Arc::new)
    }
}

// Check again at the pipe, including after waiting behind a different
// conversation. No permission snapshot is carried from one read to another.
fn guard(k: &Kernel, run: &Run, provider: &str, saved: &Receipt) -> DispatchGuard {
    let (k, run, provider, saved) = (k.clone(), run.clone(), provider.to_owned(), saved.clone());
    Arc::new(move |write| {
        k.db().write(|tx| {
            if k.stopping().is_cancelled() || candidate(&k, tx, &run, &provider)?.as_ref() != Some(&saved) {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            write();
            Ok(())
        })
    })
}

/// Return true also when evidence is missing. Falling through to the generic
/// restart driver would run the original work a second time.
pub(super) async fn recover(k: &Kernel, run: &Run) -> Result<bool> {
    if run.kind != RunKind::Chat {
        return Ok(false);
    }
    let provider: Option<String> = k.db().read(|db| {
        Ok(db.query_row("SELECT codex_provider FROM runs WHERE id=?", [&run.id], |r| r.get(0))?)
    })?;
    let Some(provider) = provider else { return Ok(false) };
    if provider.is_empty() {
        return settle(k, run, None);
    }
    let reader = Boot::reader(k, run, &provider);
    let mut found = None;
    if let Some(saved) = k.db().write(|tx| candidate(k, tx, run, &provider))?
        && let Some(history) = reader
    {
        let allowed = guard(k, run, &provider, &saved);
        let stopping = k.stopping();
        let reply = tokio::select! {
            _ = stopping.cancelled() => return Ok(true),
            reply = history.completed_reply(&saved.origin.access, &saved.accepted, allowed) => reply,
        };
        if let Some(reply) = reply {
            found = Some((provider, saved, reply));
        }
    }
    settle(k, run, found)
}

fn settle(k: &Kernel, run: &Run, found: Option<(String, Receipt, Reply)>) -> Result<bool> {
    let changed = k.db().write(|tx| {
        if k.stopping().is_cancelled() || !holds(tx, &run.id, run.turn)? || hold::is_held(tx, &run.workspace_id)? {
            return Ok(None);
        }
        let current = get(tx, &run.id)?;
        if let Some((provider, saved, reply)) = found
            && candidate(k, tx, &current, &provider)?.as_ref() == Some(&saved)
            && publish(tx, &current, &provider, &saved, &reply)?
        {
            return finish(tx, &current, &provider, &reply).map(Some);
        }
        if let Some(failed) = super::native::fail_unverified(tx, &current)? {
            return Ok(Some(failed));
        }
        write::close_broken(tx, &run.id, write::CRASHED)?;
        crate::toolbox::lose_turn(tx, &run.id, run.turn)?;
        let error = Error::new(Code::Uncertain, "This work was stopped.")
            .recovery("A tool may have run. Check the steps before trying again. Chausar did not retry or switch accounts.");
        flow::set_json(tx, &run.id, "error", &error)?;
        flow::end(tx, &run.id, RunEvent::Fail, Some(&error.message)).map(Some)
    })?;
    if let Some(r) = changed {
        live::signal(k, &r, None)
    }
    Ok(true)
}

fn finish(tx: &Tx, run: &Run, provider: &str, reply: &Reply) -> Result<Run> {
    let mut used = run.used.clone();
    used.turns += 1;
    used.cost_complete = Some(false);
    flow::set_json(tx, &run.id, "used", &used)?;
    tx.execute(
        "UPDATE runs SET result=?,turn_open=0,error=NULL,failures=0,ended_at=? WHERE id=?",
        params![reply.text, tx.now, run.id],
    )?;
    let seen = crate::conversation::last_seq(tx, &run.conversation_id)?;
    tx.execute(
        "UPDATE agent_sessions SET seen_upto=?,updated_at=?
         WHERE conversation_id=? AND agent_id=? AND provider_id=?",
        params![seen, tx.now, run.conversation_id, run.agent_id, provider],
    )?;
    // Pure transcript repair. Do not trigger learning, deliverables,
    // goal checks or handoffs from historical text.
    tx.advance::<RunMachine>(&run.id, RunEvent::Finish, None)?;
    flow::next(tx, &run.conversation_id)?;
    get(tx, &run.id)
}

fn publish(tx: &Tx, run: &Run, provider: &str, saved: &Receipt, reply: &Reply) -> Result<bool> {
    let mut q = tx.prepare_cached(
        "SELECT m.id,m.state,p.idx,p.item,p.body FROM messages m LEFT JOIN message_parts p ON m.id=p.message_id
         WHERE m.run_id=? AND m.turn=? ORDER BY m.seq,p.idx"
    )?;
    let mut rows = q.query(params![run.id, run.turn])?;
    let mut writing = None;
    let mut existing = None;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let state: String = row.get(1)?;
        if state == "writing" {
            if writing.as_ref().is_some_and(|w| w != &id) {
                return Ok(false);
            }
            writing = Some(id.clone());
        }
        let Some(body) = row.get::<_, Option<String>>(4)? else { continue };
        let item: Option<String> = row.get(3)?;
        let part: Part = serde_json::from_str(&body)?;
        if let Part::Text { text } = part {
            if item.as_ref().is_some_and(|i| reply.commentary.contains(i)) && text != reply.text {
                continue;
            }
            if existing.is_some()
                || (text != reply.text
                    && (state != "writing"
                        || item.as_ref() != Some(&reply.item)
                        || !reply.text.starts_with(&text)))
            {
                return Ok(false);
            }
            existing = Some((id, row.get::<_, u32>(2)?));
        } else if item.as_ref() == Some(&reply.item)
            || matches!(part, Part::Tool { state: crate::types::ToolState::Running, .. })
        {
            return Ok(false);
        }
    }
    drop(rows);
    let part = Part::text(reply.text.clone());
    if let Some((id, index)) = existing {
        if writing.as_ref() == Some(&id) {
            message::set_part(tx, &id, index, &part)?;
        } else if writing.is_some() {
            return Ok(false);
        }
    } else if let Some(id) = &writing {
        message::append(tx, id, Some(&reply.item), &part)?;
    } else {
        let sender = Sender::Agent { agent_id: run.agent_id.clone() };
        message::insert(
            tx,
            NewMessage {
                run: Some((&run.id, run.turn)),
                reply_to: Some(saved.origin.message.clone()),
                provenance: Provenance {
                    provider: Some(provider.into()),
                    model: saved.accepted.model.clone(),
                },
                ..NewMessage::new(&run.workspace_id, &run.conversation_id, &sender, vec![part])
            },
        )?;
    }
    if let Some(id) = writing {
        tx.execute("UPDATE messages SET reply_to=? WHERE id=?", [&saved.origin.message, &id])?;
        message::close(tx, &id, MessageEvent::Finish, None)?;
    }
    Ok(true)
}
