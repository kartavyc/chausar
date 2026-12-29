//! Save the origin when an approval is answered and deliver it when its outcome is known.

use super::{
    APPROVAL_ANSWER, Origin, WaitEvent, WaitKind, WaitMachine, heard, kind, on, tell_with_origin, withdraw,
};
use crate::mark::inline;
use crate::run::{Run, holds};
use chausar_kernel::approval::{self, Approval, ApprovalEvent, ApprovalMachine, ApprovalState};
use chausar_kernel::{Code, Ctx, Error, Event, Kernel, Result, Setup, Subscriber, Tx};
use chausar_providers::runtime::PromptGuard;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::sync::Arc;

/// Wait for an answer to a request this run made. Called when the request is made and again from
/// its event, so a crash or a quick answer in between loses nothing.
pub fn on_approval(tx: &Tx, a: &Approval) -> Result<()> {
    if a.tool == crate::side_work::OP {
        return Ok(()); // The owner can answer in chat after the current reply finishes.
    }
    let Some(run_id) = a.actor.agent_id().and(a.actor.run_id()) else { return Ok(()) };
    let Ok(run) = super::get(tx, run_id) else { return Ok(()) };
    if !run.state.is_open() {
        return withdraw(tx, run_id, "The work has ended");
    }
    // The person may have answered between the call's preflight and policy asking.
    if a.tool == crate::own::question::ANSWER && a.state == ApprovalState::Pending {
        let key = format!("question:{}", a.input["id"].as_str().unwrap_or_default());
        let stale: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM approvals WHERE id=? AND state='pending')
             AND NOT EXISTS(SELECT 1 FROM run_waits WHERE workspace_id=? AND key=? AND state='open')",
            params![a.id, a.workspace_id, key],
            |r| r.get(0),
        )?;
        if stale {
            tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Withdraw, None)?;
        }
    }
    let key = format!("approval:{}", a.id);
    if !heard(tx, run_id, &key)? {
        on(tx, &run, WaitKind::Approval, &key, &a.summary, None)?;
    }
    Ok(())
}
fn record_answer(c: &Ctx, tx: &Tx, a: &Approval) -> Result<()> {
    let (Some(run), Some(agent)) = (a.actor.run_id(), a.actor.agent_id()) else { return Ok(()) };
    // A direct chat can continue proposing shared wording after a host yes.
    // Record it here, while we still know who answered, never from the job's event.
    let wording = a.tool == chausar_kernel::policy::PROPOSE_REPLY
        && a.state == ApprovalState::Approved
        && c.is_host_owner()
        && c.approval().is_none();
    let inserted = tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,turn,at)
         SELECT r.id,?1,?2,'',0,?3 FROM runs r JOIN conversations c ON c.id=r.conversation_id
         WHERE r.id=?4 AND r.workspace_id=?5 AND r.agent_id=?6 AND r.kind='chat'
           AND (c.kind='group' OR (?7 AND c.kind='direct' AND c.origin='owner' AND c.parent_id IS NULL))
           AND r.parent_run_id IS NULL AND r.root_run_id=r.id",
        params![APPROVAL_ANSWER, format!("approval:{}", a.id), tx.now, run, a.workspace_id, agent, wording],
    )?;
    if inserted > 0 {
        crate::queue::owner_origin::save_instruction(tx, c, run, Some(tx.last_insert_rowid()))?;
    }
    Ok(())
}

const PRIVATE_READ: &str =
    "The earlier selection is no longer available. Only list again in a new private request from the owner.";

fn private_notice(a: &Approval) -> Option<&'static str> {
    match (a.tool.as_str(), a.state) {
        (crate::agent::profile_proposal::OP, ApprovalState::Done) => {
            Some("The owner saved the profile changes. Do not repeat the proposal.")
        }
        (crate::agent::profile_proposal::OP, _) => {
            Some("The profile proposal was not saved. Do not repeat the proposal.")
        }
        (crate::toolbox::FOLLOW_UPS, ApprovalState::Done) => Some(PRIVATE_READ),
        (crate::toolbox::CHANGE_FOLLOW_UP, ApprovalState::Done) => {
            Some("The owner approved the change and it was made. Do not repeat it.")
        }
        (crate::toolbox::FOLLOW_UPS | crate::toolbox::CHANGE_FOLLOW_UP, _) => {
            Some("The private request was not completed. Do not try it again.")
        }
        _ => None,
    }
}

/// Only the approval reference travels across turns. Resolve it in memory,
/// after opening the turn, including for news requeued by crash recovery.
pub(in crate::run) fn private_results(
    ctx: &chausar_kernel::Ctx,
    tx: &Tx,
    run: &Run,
    inputs: &mut [crate::context::Told],
) -> Result<Option<PromptGuard>> {
    let mut checked = Vec::new();
    for input in inputs.iter_mut().filter(|i| i.kind == kind::NEWS) {
        let Some(id) = input.reference.as_deref().and_then(|key| key.strip_prefix("approval:")) else {
            continue;
        };
        let current = crate::queue::owner_origin::approval_input_is_current(tx, &run.id, input.id)?;
        if current == Some(false) {
            input.text = REVIEW_UNAVAILABLE.into();
            continue;
        }
        let a = approval::get(tx, id)
            .ok()
            .filter(|a| a.actor == ctx.actor && ctx.workspace().ok() == Some(a.workspace_id.as_str()));
        let Some(a) = a else {
            // Older versions may have put the page itself in the queue.
            input.text = REVIEW_UNAVAILABLE.into();
            continue;
        };
        if current == Some(true) {
            checked.push(input.id);
        }
        let Some(notice) = private_notice(&a) else { continue };
        // Rows written before this check could include a private note even
        // when a read was declined or a change produced no result.
        if input.text != notice {
            tx.execute("UPDATE run_inputs SET text=? WHERE id=?", params![notice, input.id])?;
            input.text = notice.into();
        }
        if a.tool != crate::toolbox::FOLLOW_UPS || a.state != ApprovalState::Done {
            continue;
        }
        input.text =
            match ctx.k.ext::<approval::RecheckFollowUps>().and_then(|check| check.0(ctx, tx, &a).ok()) {
                Some(value) => {
                    let result = crate::toolbox::shown(&a.tool, &value);
                    format!("The owner approved the read. Do not do it again. Result:\n{result}")
                }
                None => PRIVATE_READ.into(),
            };
    }
    Ok(prompt_guard(ctx, run, checked))
}

const REVIEW_UNAVAILABLE: &str = "The original review is unavailable. Do not repeat the action.";

fn prompt_guard(ctx: &Ctx, run: &Run, inputs: Vec<i64>) -> Option<PromptGuard> {
    if inputs.is_empty() {
        return None;
    }
    let (k, id, turn) = (ctx.k.clone(), run.id.clone(), run.turn);
    let cancel = ctx.cancel.clone();
    Some(Arc::new(move || {
        k.db().write(|tx| {
            if cancel.is_cancelled() || !holds(tx, &id, turn)? {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            for input in &inputs {
                if crate::queue::owner_origin::approval_input_is_current(tx, &id, *input)? != Some(true) {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "The approval answer is no longer available. Review the request again.",
                    ));
                }
            }
            Ok(())
        })
    }))
}

fn meet_approval(tx: &Tx, a: &Approval, text: &str) -> Result<()> {
    let Some(run) = a.actor.agent_id().and(a.actor.run_id()) else { return Ok(()) };
    let key = format!("approval:{}", a.id);
    let wait: Option<String> = tx
        .prepare_cached(
            "SELECT id FROM run_waits WHERE workspace_id=? AND run_id=? AND key=? AND kind='approval' AND state='open'",
        )?
        .query_row(params![a.workspace_id, run, key], |r| r.get(0))
        .optional()?;
    if let Some(id) = wait {
        tx.advance::<WaitMachine>(&id, WaitEvent::Meet, None)?;
        crate::run::write::settled_wait(tx, run, &id)?;
        // These two endings carry no answer, edited call, or result. Earlier answered
        // approvals without provenance still get news but cannot authorize a team read.
        let kind = match a.state {
            ApprovalState::Expired | ApprovalState::Withdrawn => kind::STATUS,
            _ => kind::NEWS,
        };
        tell_with_origin(tx, run, kind, Some(&key), text, Origin::ApprovalAnswer)?;
    }
    Ok(())
}

/// Requests hold the run that made them, and answers go back to it.
struct Approvals;
#[async_trait::async_trait]
impl Subscriber for Approvals {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if matches!(e.kind.as_str(), "watching" | approval::MEMBER_MAIL_CONFIRMED) {
            return Ok(());
        }
        let a = match k.db().read(|c| approval::get(c, &e.entity_id)) {
            Ok(a) => a,
            Err(_) => return Ok(()),
        };
        // A program's own request is answered inside the turn that is waiting for it.
        if a.tool == crate::permit::OP {
            return Ok(());
        }
        if e.kind != "state" {
            return k.db().write(|tx| on_approval(tx, &a));
        }
        if a.tool == crate::side_work::OP {
            return match a.state {
                ApprovalState::Approved | ApprovalState::Pending => Ok(()),
                _ => k.db().write(|tx| crate::toolbox::settle_asked(tx, &a)),
            };
        }
        k.db().write(|tx| {
            let member = matches!(a.tool.as_str(), "inbox.send" | "mail.send") && tx.prepare_cached(
                "SELECT 1 FROM events WHERE workspace_id=? AND topic='approvals' AND kind=? AND entity_id=?",
            )?.exists(params![a.workspace_id, approval::MEMBER_MAIL_CONFIRMED, a.id])?;
            let reviewer = if member { "A teammate" } else { "The owner" };
            let note = a.answer_note.as_deref().filter(|n| !n.trim().is_empty()).map(|n| format!(" They added: \"{n}\"")).unwrap_or_default();
            // Worked out from what the agent asked and from records, so it can hold anyone's words.
            let asked = inline("your request", &a.summary);
            let text = match a.state {
                ApprovalState::Pending | ApprovalState::Approved => return Ok(()),
                _ if let Some(notice) = private_notice(&a) => notice.into(),
                ApprovalState::Done => {
                    let result = crate::toolbox::shown(&a.tool, a.result.as_ref().unwrap_or(&Value::Null));
                    if member && a.result.as_ref().is_some_and(|result| result["state"] == "queued") {
                        format!("A teammate confirmed this email and it is waiting to be sent: {asked}. Do not send it again.")
                    } else {
                        format!("{reviewer} said yes and it has been done: {asked}.{note} Do not do it again. Result:\n{result}")
                    }
                }
                ApprovalState::Failed => {
                    let why = a.result.as_ref().and_then(|r| r["message"].as_str()).unwrap_or("it did not work");
                    let why = inline("the error", why);
                    let uncertain = a.result.as_ref().is_some_and(|r| r["code"] == json!("uncertain"));
                    if uncertain {
                        format!("{reviewer} said yes to: {asked}. We could not confirm whether it happened ({why}). Do not repeat it. Check, or tell the owner what is unclear.")
                    } else {
                        format!("{reviewer} said yes to: {asked}, but it failed: {why}{note}")
                    }
                }
                ApprovalState::Declined => format!("The owner said no to: {asked}.{note} Do not look for another way to do the same thing. Carry on without it, or adjust if they said how."),
                ApprovalState::Expired => format!("Nobody answered in time about: {asked}. It was not done. Do not repeat the request or try another route."),
                ApprovalState::Withdrawn => format!("The request was withdrawn: {asked}. It was not done."),
            };
            crate::toolbox::settle_asked(tx, &a)?;
            meet_approval(tx, &a, &text)?;
            Ok(())
        })
    }
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(approval::RecordAnswerOrigin(record_answer)));
    s.subscribe("agents.approvals", &["approvals"], Approvals);
}
