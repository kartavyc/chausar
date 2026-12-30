//! A turn that failed: another provider, a wait, or an honest end.

use super::MAX_FAILURES;
use crate::agent::Agent;
use crate::message;
use crate::run::check_in::{self, Mode, Saved};
use crate::run::waits::{self, WaitKind};
use crate::run::{Run, RunEvent, RunKind, RunMachine, RunState, drive, flow, get, live, removed, reopen};
use crate::session;
use crate::types::*;
use chausar_kernel::{Actor, Code, Error, Kernel, Ms, Result};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::params;

/// The provider broke, refused or ran out. Try another if the owner allowed one, wait if waiting
/// helps, and otherwise say so plainly.
pub(super) fn failed(
    k: &Kernel,
    hub: &ProviderHub,
    run: &Run,
    a: &Agent,
    client: Option<&Resolved>,
    e: Error,
    provider_activity: bool,
) -> Result<()> {
    let taken = ProviderHub::is_removal(&e);
    // Never let a transport error of unknown outcome invite fallback, a
    // timer or a fresh agent step. A confirmed limit keeps its normal wait.
    let e = if run.reopen.is_some() && client.is_none() {
        check_in::unavailable()
    } else if run.reopen.is_some() && chausar_providers::codex::recovery::reopen_timeout(&e) {
        Error { code: Code::Conflict, data: None, ..e }
    } else if run.reopen.is_some()
        || crate::run::pool::opening(run)
            && run.turn_open
            && matches!(e.code, Code::Timeout | Code::Unavailable | Code::Internal)
        || reopen::routine(run)
            && client.is_some()
            && (matches!(e.code, Code::Timeout | Code::Unavailable | Code::Internal)
                || provider_activity && ProviderHub::worth_falling_back(&e))
    {
        reopen::uncertain()
    } else {
        e
    };
    let removal = ProviderHub::is_removal(&e);
    let provider =
        client.map(|r| r.provider_id.as_str()).or(run.choice.provider_id.as_deref()).unwrap_or("default");
    if k.db().read(|db| crate::queue::openai::private_chat(db, &run.conversation_id))? {
        tracing::warn!(run = %run.id, code = ?e.code, "a model client reply failed");
    } else {
        tracing::warn!(run = %run.id, provider, error = ?e, "a turn failed");
    }
    let mut tried = run.tried.clone();
    if !tried.iter().any(|t| t == provider) {
        tried.push(provider.to_string());
    }
    // Work that follows the usual AI goes on when the owner chooses the next one.
    let waits_for = if removal && run.choice.provider_id.is_none() { "default" } else { provider };
    let switchable = ProviderHub::worth_falling_back(&e);
    let pinned = crate::run::pool::bound(run)
        || run.reply_account.is_some()
        || run.check_in == Some(Mode::Selected)
        || run.limited.is_some();
    let failures = run.failures + 1;
    let r = k.db().write(|tx| {
        let mut now = get(tx, &run.id)?;
        if now.state != RunState::Working || now.turn != run.turn {
            return Ok(now);
        }
        if now.turn_open && e.code == Code::Uncertain && reopen::routine(run) {
            crate::toolbox::lose_turn(tx, &run.id, run.turn)?;
            if taken {
                removed::note(tx, &now, provider, provider_activity)?;
            }
            return drive::fail(tx, &now, &e);
        }
        if now.turn_open {
            let why = if removal { "The AI you ran on was taken out of use." } else { "The model was cut off." };
            drive::interrupted(tx, &now, why)?;
            if removal {
                removed::note(tx, &now, provider, provider_activity)?;
            }
        }
        if let Some(why) = flow::over_limit(tx, &now)? {
            return drive::exhaust(tx, &now, &why);
        }
        // The runtime may stop before reporting a tool event. The host also records calls
        // independently. A failed turn with any such work needs a human check before retry.
        if now.turn_open && (switchable || e.code == Code::Internal) && (provider_activity
            || tx.query_row("SELECT EXISTS(SELECT 1 FROM run_calls WHERE run_id=? AND turn=?)",
                params![run.id,run.turn], |r| r.get::<_,bool>(0))?) {
            if reopen::routine(run) {
                return drive::fail(tx, &now, &reopen::uncertain());
            }
            // A transient provider error would let the task start a fresh attempt, without
            // the completed and uncertain calls recorded against this run.
            let stop = Error { code: Code::Uncertain, ..e.clone() }
                .recovery("A tool may have run. Check the steps before trying again. Chausar did not retry or switch accounts.");
            return drive::fail(tx, &now, &stop);
        }
        if removal && let Some(r) = removed::back(hub, tx, &now, client)? {
            return Ok(r);
        }
        let current = crate::agent::get(tx, &run.agent_id)?;
        let reset_at = e.data.as_ref().and_then(|d| d["retry_at"].as_i64()).filter(|t| *t > tx.now);
        // A work chat with its own list uses only that list, even if it is empty.
        if switchable && !pinned && !provider_activity && !a.profile.wait_for_ai
            && !current.profile.wait_for_ai
            // One AI for every agent means exactly that one, also when it is out of order.
            && a.required_ai.is_none() && current.required_ai.is_none()
            && (now.backups.is_some() || current.profile.fallbacks == a.profile.fallbacks)
            && let Some(o) = hub.fallback_in(
                tx,
                &now.workspace_id,
                now.backups.as_deref().unwrap_or(&current.profile.fallbacks),
                now.backups.is_none(),
                &tried,
            )?
        {
            crate::run::model_route::switched(tx, hub, &now, &current, client.filter(|_| e.code == Code::RateLimited), &o, reset_at)?;
            let choice =
                Choice { provider_id: Some(o.provider_id.clone()), model: o.model.clone(), effort: o.effort };
            let saved = Saved {
                choice,
                backups: run.backups.clone(),
                agent_choice: run.agent_choice.clone(),
                check_in: run.check_in,
                ..Default::default()
            };
            flow::set_json(tx, &run.id, "choice", &saved)?;
            flow::set_json(tx, &run.id, "tried", &tried)?;
            message::note(
                tx,
                &run.workspace_id,
                &run.conversation_id,
                vec![Part::note(format!("{} Continuing with {}.", e.message, o.provider_name))],
            )?;
            return get(tx, &run.id);
        }
        tx.execute("UPDATE runs SET failures=? WHERE id=?", params![failures, run.id])?;
        if let Some(client) = client && (e.code == Code::RateLimited || now.limited.is_some()) {
            // A replacement gets just this retry. A second limit belongs to the
            // new client, and an outage must return to ordinary timed backoff.
            now.choice.provider_id = Some(client.provider_id.clone());
            // The default may supply a model and effort that change during the wait.
            if e.code == Code::RateLimited && a.required_ai.is_none() {
                now.choice.model.clone_from(&client.model);
                now.choice.effort = client.effort;
            }
            now.limited = (e.code == Code::RateLimited).then(|| client.client_id.clone());
            let saved = Saved {
                choice: now.choice.clone(),
                backups: now.backups.clone(),
                agent_choice: now.agent_choice.clone(),
                pool: now.pool.clone(),
                own: now.own_ai.clone(),
                check_in: now.check_in,
                reply_account: now.reply_account.clone(),
                reply_history: now.reply_history.clone(),
                limited: now.limited.clone(),
                reopen: None, reset_at: now.limited.as_ref().and(reset_at),
            };
            flow::set_json(tx, &run.id, "choice", &saved)?;
        }
        let wait = |title: String, until: Option<Ms>| -> Result<Run> {
            // The queue can explain these waits using fixed copy, without projecting provider
            // diagnostics or the account key. Only classify an actual wait after fallback checks.
            let notice = if now.kind == RunKind::Chat && matches!(now.actor, Actor::Owner | Actor::Person { .. }) {
                if e.code == Code::AuthRequired && e.data.as_ref().is_some_and(|d| d["provider"].is_string()) {
                    "The AI for this chat needs sign-in or an updated key."
                } else if until.is_some() && chausar_providers::codex::recovery::lost(&e) {
                    "The AI connection was interrupted. Chausar will try again automatically."
                } else {
                    &title
                }
            } else {
                &title
            };
            waits::on(tx, &now, WaitKind::Provider, &format!("provider:{waits_for}"), notice, until)?;
            tx.advance::<RunMachine>(&run.id, RunEvent::Wait, Some(&title))?;
            flow::next(tx, &run.conversation_id)?;
            get(tx, &run.id)
        };
        let shown = Part::Error { error: Error { detail: None, ..e.clone() } };
        match e.code {
            // A later tick can pick up a repaired account. Don't park this check forever.
            Code::AuthRequired | Code::Missing if run.check_in.is_some() => {
                drive::fail(tx, &now, &check_in::unavailable())
            }
            Code::AuthRequired | Code::Missing => {
                message::note(tx, &run.workspace_id, &run.conversation_id, vec![shown])?;
                wait(e.message.clone(), None)
            }
            // It never ran on an account picked for it, so the next usual one may take it up.
            Code::NotFound if removal && run.choice.provider_id.is_none() && run.check_in.is_none() => {
                message::note(tx, &run.workspace_id, &run.conversation_id, vec![shown])?;
                wait(e.message.clone(), None)
            }
            Code::RateLimited => {
                // Uncertain tool work and permitted fallback were handled above.
                // Only the scheduler can release this occurrence instead of waiting.
                if now.kind == RunKind::Ask
                    && let Some(id) = crate::ask::routine_run(&now.actor)
                    && let Some(policy) = k.ext::<chausar_kernel::check_in::SkipRoutineLimit>()
                    && policy.0(tx, &now.workspace_id, id)?
                {
                    let mut data = e.data.as_ref().and_then(|d| d.as_object()).cloned().unwrap_or_default();
                    data.insert("provider".into(), provider.into());
                    return drive::fail(tx, &now, &e.clone().data(data.into()));
                }
                let at = reset_at.unwrap_or(tx.now + flow::patience(failures));
                if failures == 1 {
                    message::note(
                        tx,
                        &run.workspace_id,
                        &run.conversation_id,
                        vec![Part::note(format!(
                            "{} It continues by itself when the limit resets.",
                            e.message
                        ))],
                    )?;
                }
                wait(e.message.clone(), Some(at))
            }
            Code::Unavailable | Code::Timeout if failures <= MAX_FAILURES => {
                wait(format!("{} Trying again soon.", e.message), Some(tx.now + flow::patience(failures)))
            }
            Code::Internal if failures <= 1 => {
                // Possibly a broken session. Once more, from the history.
                session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
                get(tx, &run.id)
            }
            Code::BudgetExceeded if now.kind == RunKind::Chat && now.actor == Actor::Owner
                && client.is_some_and(|r| !provider_activity || !r.runtime.capabilities().executes
                    && !r.runtime.unattributed_tool_steps()) => {
                let mut error = e.clone();
                if let Some(data) = error.data.as_mut().and_then(|d| d.as_object_mut())
                    && data.get("provider").and_then(|v| v.as_str()) == Some(provider)
                {
                    data.insert("reply_run".into(), now.id.clone().into());
                    data.insert("reply_turn".into(), now.turn.into());
                }
                drive::fail(tx, &now, &error)
            }
            _ => drive::fail(tx, &now, &e),
        }
    })?;
    live::signal(k, &r, None);
    Ok(())
}
