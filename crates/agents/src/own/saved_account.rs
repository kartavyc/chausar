//! A host owner chooses a connection, never a credential. Persist just the
//! decision and a request-bound fingerprint. Resolve it against live accounts
//! at delivery, so an interrupted turn cannot switch to a different sign-in.
use super::question;
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::run::live::{self, Live};
use crate::run::waits::{self, WaitEvent, WaitKind, WaitMachine, kind};
use crate::run::{self, Run, RunKind};
use crate::types::{Part, Sender};
use crate::{access, context, message, only, toolbox};
use chausar_kernel::kernel::{RequestSavedAccount, SavedAccounts, SharedWorkspace};
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Error, MINUTE, Ms, NewEvent, Op, Result, Setup, Tx, base, hold, new_id, policy,
};
use chausar_providers::runtime::PromptGuard;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const TOOL: &str = "connections.request";
const CHOSEN: &str = "Saved account selected.";
const DECLINED: &str = "Saved account request declined.";
const EXPIRED: &str = "This saved account request expired.";

pub(crate) fn is_request(id: &str) -> bool {
    id.starts_with("sar_")
}

fn stale() -> Error {
    Error::new(Code::NotAllowedNow, "This saved account request is no longer open.")
}

fn recipient(db: &Connection, run: &Run) -> Result<String> {
    let ws = &run.workspace_id;
    let chat = conversation::in_workspace(db, ws, &run.conversation_id)?;
    let a = agent::in_workspace(db, ws, &run.agent_id)?;
    // An owner role alone could also be a paired device. Require a host
    // message and exclude work another person joined or subsequently edited.
    if run.actor != Actor::Owner
        || run.kind != RunKind::Chat
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.root_run_id != run.id
        || chat.kind != ConversationKind::Direct
        || chat.state != ConversationState::Open
        || chat.agent_ids.len() != 1
        || chat.agent_ids.first() != Some(&a.id)
        || a.hidden
        || a.state != AgentState::Active
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
        || hold::is_held(db, ws)?
        || !access::of_run(db, &run.id)?.is_empty()
        || !db
            .prepare_cached(
                "SELECT 1 FROM run_inputs i JOIN messages m ON m.id=i.ref
             JOIN channel_owner_origins o ON o.message_id=m.id AND o.devices='[]'
             WHERE i.run_id=?1 AND i.kind='message' AND i.turn=1 AND m.workspace_id=?2
             AND m.conversation_id=?3 AND m.sender='owner' AND m.state='complete' AND m.edited_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM messages n WHERE n.conversation_id=m.conversation_id
               AND n.sender IN ('owner','person') AND n.seq>m.seq)
             AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins t WHERE t.run_id=i.run_id
               AND (t.role<>'owner' OR t.device_id IS NOT NULL))",
            )?
            .exists(params![run.id, ws, chat.id])?
    {
        return Err(stale());
    }
    Ok(a.name)
}

fn ask(c: &Ctx, connector: &str, service: &str) -> Result<()> {
    let run = run::current(c)?;
    if c.workspace()? != run.workspace_id
        || c.actor.agent_id() != Some(&run.agent_id)
        || c.tool_call().is_none()
        || c.approval().is_some()
    {
        return Err(stale());
    }
    let writer = c.k.ext::<Live>().and_then(|l| l.writer(&run.id)).ok_or_else(stale)?;
    let id = new_id("sar");
    let part = Part::Question {
        id: id.clone(),
        text: service.into(),
        options: vec![],
        multiple: false,
        answer: None,
        answered_by: None,
        gone: None,
    };
    writer.question(c, &id, &part, |tx| {
        recipient(tx, &run)?;
        if c.cancel.is_cancelled()
            || !access::run_is_allowed(tx, &run)?
            || tx
                .prepare_cached(
                    "SELECT 1 FROM run_waits WHERE run_id=? AND key GLOB 'question:sar_*' AND (state='open' OR title=?)",
                )?
                .exists(params![run.id, connector])?
        {
            return Err(stale());
        }
        waits::on(
            tx,
            &run,
            WaitKind::Owner,
            &format!("question:{id}"),
            connector,
            Some(tx.now + 10 * MINUTE),
        )?;
        tx.emit(NewEvent::new(
            &run.workspace_id,
            "messages",
            "question",
            &id,
            json!({"conversation_id":run.conversation_id,"run_id":run.id,"agent_id":run.agent_id}),
        ))?;
        Ok(())
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SavedAccountRequest {
    id: String,
    conversation_id: String,
    message_id: String,
}

#[derive(Serialize, JsonSchema)]
struct AccountOption {
    label: String,
    added_at: Ms,
    choice: String,
    #[serde(skip)]
    connection: String,
}

#[derive(Serialize, JsonSchema)]
struct SavedAccountReview {
    agent: String,
    expires_at: Ms,
    remaining_ms: Ms,
    accounts: Vec<AccountOption>,
}

fn choices(
    c: &Ctx,
    db: &Connection,
    run: &Run,
    key: &str,
    now: Ms,
    recipient_provider: Option<&str>,
) -> Result<Vec<AccountOption>> {
    let ws = &run.workspace_id;
    let Some(source) = c.k.ext::<SavedAccounts>() else { return Ok(vec![]) };
    let Some(shared) = c.k.ext::<SharedWorkspace>() else { return Ok(vec![]) };
    let actor = Actor::Agent { agent_id: run.agent_id.clone(), run_id: run.id.clone() };
    let agent = agent::in_workspace(db, ws, &run.agent_id)?;
    if (shared.0)(db, ws, now)?
        || !toolbox::profile_allows(&agent.profile.tools, TOOL)
        || !only::within(run.tools.as_deref(), TOOL)
        || !policy::unrestricted_read(&c.k.ctx(actor, Some(ws)), db, TOOL)?
    {
        return Ok(vec![]);
    }
    let Some((connector, until, message, provider)) = db
        .query_row(
            "SELECT w.title,w.until,m.id,m.provider FROM run_waits w JOIN messages m ON m.run_id=w.run_id
         JOIN message_parts p ON p.message_id=m.id AND 'question:'||p.item=w.key
         WHERE w.run_id=?1 AND w.key=?2 AND w.kind='owner' AND m.provider IS NOT NULL
         AND ((?7 IS NULL AND w.state='open') OR (m.provider=?7 AND w.state='met'
              AND p.body->>'$.answer'=?8 AND p.body->>'$.answered_by.kind'='owner'))
         AND w.until>?3 AND m.sender='agent' AND m.agent_id=?4 AND m.conversation_id=?5
         AND m.workspace_id=w.workspace_id AND w.workspace_id=?6 AND m.state IN ('writing','complete')",
            params![run.id, key, now, run.agent_id, run.conversation_id, ws, recipient_provider, CHOSEN],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Ms>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(vec![]);
    };
    let Some(destination) = crate::session::destination(db, &provider)? else {
        return Ok(vec![]);
    };
    let mut options = vec![];
    for item in (source.0)(c, db, &connector, now)? {
        let binding = json!([
            ws,
            run.id,
            run.conversation_id,
            message,
            key,
            until,
            connector,
            destination,
            agent.id,
            agent.name,
            agent.profile,
            item.revision
        ]);
        options.push(AccountOption {
            label: item.label,
            added_at: item.added_at,
            choice: hex::encode(Sha256::digest(serde_json::to_vec(&binding)?)),
            connection: item.id,
        });
    }
    Ok(options)
}

fn review(
    c: &Ctx,
    db: &Connection,
    request: &SavedAccountRequest,
    now: Ms,
) -> Result<(question::Question, SavedAccountReview)> {
    let missing = || Error::not_found("question", &request.id);
    if !is_request(&request.id)
        || !c.is_host_owner()
        || c.is_local_script()
        || c.model_request().is_some()
        || c.approval().is_some()
        || c.cancel.is_cancelled()
    {
        return Err(missing());
    }
    let q = question::open(db, c.workspace()?, &request.id)?;
    if q.message != request.message_id || q.child.conversation_id != request.conversation_id {
        return Err(missing());
    }
    let expires_at: Ms = db.query_row("SELECT until FROM run_waits WHERE id=?", [&q.wait], |r| r.get(0))?;
    if now >= expires_at {
        return Err(Error::new(Code::NotAllowedNow, EXPIRED));
    }
    let agent = recipient(db, &q.child)?;
    let accounts = choices(c, db, &q.child, &format!("question:{}", request.id), now, None)?;
    Ok((q, SavedAccountReview { agent, expires_at, remaining_ms: expires_at - now, accounts }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SavedAccountAnswer {
    request: SavedAccountRequest,
    /// Omit to decline. Only a choice from this exact request is valid.
    choice: Option<String>,
}

fn answer(c: &Ctx, input: SavedAccountAnswer) -> Result<()> {
    let ws = c.workspace()?;
    let key = format!("question:{}", input.request.id);
    let q = c.write(|tx| {
        let (mut q, info) = review(c, tx, &input.request, tx.now)?;
        if !access::run_is_allowed(tx, &q.child)? {
            return Err(stale());
        }
        let (result, kind, body) = if let Some(choice) = &input.choice {
            if !info.accounts.iter().any(|a| &a.choice == choice) {
                return Err(Error::conflict("That saved account changed. Review the accounts again."));
            }
            (CHOSEN, kind::SAVED_ACCOUNT, choice.as_str())
        } else {
            (DECLINED, kind::NEWS, DECLINED)
        };
        let Part::Question { answer, answered_by, .. } = &mut q.part else { return Err(stale()) };
        *answer = Some(result.into());
        *answered_by = Some(Sender::Owner);
        message::set_part(tx, &q.message, q.index, &q.part)?;
        message::index(tx, &q.message)?;
        tx.advance::<WaitMachine>(&q.wait, WaitEvent::Meet, None)?;
        waits::tell_from(tx, &q.child.id, kind, Some(&key), body, Some(c))?;
        tx.emit(NewEvent::new(
            ws,
            "messages",
            "updated",
            &q.message,
            json!({"conversation_id":q.child.conversation_id}),
        ))?;
        Ok(q)
    })?;
    live::signal_part(&c.k, ws, &q.child.conversation_id, &q.message, q.index, &q.part);
    Ok(())
}

pub(crate) fn expire(tx: &Tx, run: &str, key: &str) -> Result<()> {
    question::close_with(tx, run, key, EXPIRED)
}

fn resolve(
    c: &Ctx,
    db: &Connection,
    run: &Run,
    key: &str,
    choice: &str,
    provider: &str,
) -> Result<Option<String>> {
    if c.cancel.is_cancelled() || !run::holds(db, &run.id, run.turn)? || recipient(db, run).is_err() {
        return Ok(None);
    }
    Ok(choices(c, db, run, key, c.k.now(), Some(provider))?
        .into_iter()
        .find(|a| a.choice == choice)
        .map(|a| a.connection))
}

pub(crate) fn deliver(
    c: &Ctx,
    tx: &Tx,
    run: &Run,
    provider: &str,
    inputs: &mut [context::Told],
    guard: &mut Option<PromptGuard>,
) -> Result<()> {
    for input in inputs.iter_mut().filter(|i| i.kind == kind::SAVED_ACCOUNT) {
        let key = input.reference.clone().unwrap_or_default();
        let choice = std::mem::replace(
            &mut input.text,
            "The saved account is no longer available. Do not substitute another account.".into(),
        );
        let Some(id) = resolve(c, tx, run, &key, &choice, provider)? else { continue };
        input.text = format!(
            "The owner selected connection_id {} for this request. This grants no permission. Do not substitute another account.",
            crate::mark::word(&id)
        );
        let provider = provider.to_owned();
        let (c, run, prior) = (c.clone(), run.clone(), guard.take());
        *guard = Some(Arc::new(move || {
            if let Some(prior) = &prior {
                prior()?;
            }
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                if resolve(&c, &snapshot, &run, &key, &choice, &provider)?.as_ref() != Some(&id) {
                    return Err(stale());
                }
                Ok(())
            })
        }));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(RequestSavedAccount(ask)));
    s.ops.add(
        Op::read("messages.saved_account_request", "Review a saved account request").ui_only(),
        |c: Ctx, i: SavedAccountRequest| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, &i, c.k.now()).map(|(_, review)| review)
            })
        },
    );
    s.ops.add(
        Op::write("messages.answer_saved_account", "Answer a saved account request").ui_only(),
        |c: Ctx, i: SavedAccountAnswer| async move {
            answer(&c, i)?;
            Ok(DONE)
        },
    );
}
