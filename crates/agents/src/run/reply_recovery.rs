//! Finish just the interrupted answer. The chat preference, queue, budget and
//! original call journal stay put. Even a repeated tool request cannot act.
use super::{
    Run, RunKind, RunResume, RunState, check_in::Saved, flow, in_workspace, live, outside, waits::WaitKind,
};
use crate::conversation::{self, ConversationState};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
struct FinishReply {
    id: String,
    /// Owner's review of this interrupted reply.
    revision: String,
    choice: Choice,
    /// The selected provider's backup_revision from providers.list.
    account_revision: String,
}

pub(super) fn changed() -> Error {
    Error::conflict("This AI review was already used or is no longer valid. Review it again.")
}

fn exhausted(run: &Run) -> Option<&str> {
    match (run.state, run.waiting.as_slice()) {
        (RunState::Waiting, [w])
            if w.kind == WaitKind::Provider && w.until.is_some() && run.limited.is_some() =>
        {
            let id = w.key.strip_prefix("provider:")?;
            (run.choice.provider_id.as_deref() == Some(id)).then_some(id)
        }
        (RunState::Failed, []) => {
            let error = run.error.as_ref()?;
            let data = error.data.as_ref()?;
            if error.code != Code::BudgetExceeded
                || data["reason"] == "openrouter_in_flight_budget"
                || data["reply_run"] != run.id
                || data["reply_turn"] != run.turn
            {
                return None;
            }
            data["provider"].as_str()
        }
        _ => None,
    }
}

pub(super) fn revision(db: &Connection, run: &Run) -> Result<Option<String>> {
    let Some(provider) = exhausted(run) else { return Ok(None) };
    if run.actor != Actor::Owner
        || run.kind != RunKind::Chat
        || run.turn_open
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.plan_gate.is_some()
        || run.own_ai.is_some()
        || crate::agent::required_ai::read(db, &run.workspace_id)?.is_some()
        || crate::queue::request::restricted(db, &run.id)?
        || crate::queue::browser_excerpt::key(db, &run.id)?.is_some()
    {
        return Ok(None);
    }
    let chat = conversation::in_workspace(db, &run.workspace_id, &run.conversation_id)?;
    if !conversation::direct_context(db, &chat)?
        || chat.state != ConversationState::Open
        || chat.agent_ids.as_slice() != [run.agent_id.as_str()]
        || chat.parent_id.is_some()
        || chat.queued != 0
        || chat.active.iter().any(|other| other.id != run.id)
        || !outside::unresolved_turns(db, run)?.is_empty()
        || db.prepare_cached("SELECT 1 FROM run_calls WHERE run_id=? AND state<>'done'")?.exists([&run.id])?
    {
        return Ok(None);
    }
    // A waiting run can absorb another queued message. Do not forward that
    // instruction, or revive a message that was withdrawn or left behind.
    if !db
        .prepare_cached(
            "SELECT 1 FROM run_inputs i JOIN messages m ON m.id=i.ref
         WHERE i.run_id=?1 AND i.kind='message' AND m.conversation_id=?2 AND m.sender='owner'
           AND m.state='complete' AND m.edited_at IS NULL AND m.seq>?3
           AND NOT EXISTS (SELECT 1 FROM run_inputs other WHERE other.run_id=?1
                           AND other.kind='message' AND other.ref IS NOT NULL AND other.id<>i.id)
           AND NOT EXISTS (SELECT 1 FROM messages newer WHERE newer.conversation_id=?2
                           AND newer.seq>m.seq AND newer.sender IN ('owner','person'))",
        )?
        .exists(params![run.id, chat.id, crate::message::context_floor(db, &chat.id)?])?
    {
        return Ok(None);
    }
    let seen = (
        &run.id,
        run.turn,
        run.updated_at,
        &run.waiting,
        provider,
        &run.choice,
        &chat.choice,
        &chat.next_ai,
        conversation::last_seq(db, &chat.id)?,
    );
    Ok(Some(hex::encode(Sha256::digest(serde_json::to_vec(&seen)?))))
}

pub(super) fn check_account(c: &Ctx, db: &Connection, pick: &Choice, revision: &str) -> Result<()> {
    let hub = c.k.ext::<ProviderHub>().ok_or_else(changed)?;
    if pick.model.is_none() || !hub.reviewed_pick(db, c.workspace()?, pick, revision)? {
        return Err(Error::conflict("The AI account or address changed. Choose the AI again."));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("runs.finish_reply", "Finish this reply with another AI").ui_only(),
        |c: Ctx, i: FinishReply| async move {
            let ws = c.workspace()?;
            let run = c.write(|tx| {
                let run = in_workspace(tx, ws, &i.id)?;
                if c.actor != Actor::Owner
                    || revision(tx, &run)?.as_ref() != Some(&i.revision)
                    || exhausted(&run) == i.choice.provider_id.as_deref()
                {
                    return Err(changed());
                }
                check_account(&c, tx, &i.choice, &i.account_revision)?;
                let saved = Saved {
                    choice: i.choice,
                    backups: Some(vec![]),
                    reply_account: Some(i.account_revision),
                    ..Default::default()
                };
                flow::set_json(tx, &run.id, "choice", &saved)?;
                tx.execute("UPDATE runs SET tools='[]' WHERE id=?", [&run.id])?;
                flow::resume(tx, ws, &c, RunResume { id: run.id, note: None, budget: None })
            })?;
            live::signal(&c.k, &run, None);
            Ok(run)
        },
    );
}
