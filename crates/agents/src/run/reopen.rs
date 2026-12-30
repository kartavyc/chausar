//! Only a timed-out restore, before the adapter sent a prompt, may repeat.
//! Keep the occurrence and its original input on the same run and provider.
use super::check_in::{self, Saved};
use super::waits::{self, WaitKind};
use super::{Run, RunEvent, RunKind, RunMachine, drive, flow, get, holds, live};
use crate::context::{self, Session};
use chausar_kernel::{Code, Error, Kernel, Result, Tx, check_in::ResolveCheckIn, hold};
use chausar_providers::{Choice, ProviderHub, Resolved, codex::recovery::Reopen};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

pub(super) fn routine(run: &Run) -> bool {
    run.kind == RunKind::Ask && crate::ask::routine_run(&run.actor).is_some()
}

pub(super) fn uncertain() -> Error {
    Error::new(Code::Uncertain, "This work was stopped.").recovery(
        "A tool may have run. Check the steps before trying again. Chausar did not retry or switch accounts.",
    )
}

fn choice(r: &Resolved) -> Choice {
    Choice { provider_id: Some(r.provider_id.clone()), model: r.model.clone(), effort: r.effort }
}

fn candidate(k: &Kernel, tx: &Tx, run: &Run, r: &Resolved, s: &Session) -> Result<Option<(Reopen, String)>> {
    if !routine(run)
        || run.limited.is_some()
        || !matches!((run.turn, &run.reopen), (1, None) | (2, Some(_)))
        || !holds(tx, &run.id, run.turn)?
        || hold::is_held(tx, &run.workspace_id)?
    {
        return Ok(None);
    }
    let Some(session) = &s.id else { return Ok(None) };
    let Some(access) =
        k.ext::<ProviderHub>().and_then(|h| h.codex_access(k, tx, &run.workspace_id, &r.provider_id))
    else {
        return Ok(None);
    };
    let Some(lookup) = k.ext::<ResolveCheckIn>() else { return Ok(None) };
    lookup.0(tx, &run.workspace_id, &run.actor, tx.now)?;
    let scope = (&run.id, &run.actor, &run.conversation_id, &run.agent_id, &r.client_id, choice(r));
    // Bind the original keyed ask, including its author and prompt. Do not
    // include timer news, which is added to the run on wake.
    let original: Option<(String, String)> = tx
        .query_row(
            "SELECT ref, text FROM run_inputs WHERE run_id=? AND ref GLOB 'ask-v1:*' ORDER BY id LIMIT 1",
            [&run.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some(original) = original else { return Ok(None) };
    let binding = serde_json::to_vec(&(scope, original, &access, session, s.seen_upto))?;
    let digest = hex::encode(Sha256::digest(binding));
    let (k, id, turn, provider) = (k.clone(), run.id.clone(), run.turn, r.provider_id.clone());
    let check = Reopen {
        access,
        retry: run.reopen.is_some(),
        allowed: Box::new(move |expected| {
            k.db()
                .write(|tx| {
                    let current = get(tx, &id)?;
                    let ws = &current.workspace_id;
                    lookup.0(tx, ws, &current.actor, tx.now)?;
                    Ok(holds(tx, &id, turn)?
                        && !hold::is_held(tx, ws)?
                        && k.ext::<ProviderHub>()
                            .and_then(|h| h.codex_access(&k, tx, ws, &provider))
                            .as_ref()
                            == Some(expected))
                })
                .unwrap_or(false)
        }),
    };
    Ok(Some((check, digest)))
}

pub(super) fn open(
    k: &Kernel,
    tx: &Tx,
    run: &Run,
    r: &Resolved,
    s: &Session,
) -> Result<Option<(Reopen, String)>> {
    let attempt = candidate(k, tx, run, r, s)?;
    if let Some(expected) = &run.reopen
        && attempt.as_ref().map(|(_, binding)| binding) != Some(expected)
    {
        return Err(check_in::unavailable());
    }
    Ok(attempt)
}

pub(super) fn wait(k: &Kernel, run: &Run, r: &Resolved, before: &str, error: &Error) -> Result<()> {
    let now = k.db().write(|tx| {
        let current = get(tx, &run.id)?;
        if !holds(tx, &run.id, run.turn)? {
            return Ok(current);
        }
        let s = context::session(tx, &run.conversation_id, &run.agent_id, &r.provider_id)?;
        // The tool host can have recorded work even if no tool event arrived.
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM run_calls WHERE run_id=?)", [&run.id], |row| {
            row.get::<_, bool>(0)
        })? {
            return drive::fail(tx, &current, &uncertain());
        }
        if candidate(k, tx, &current, r, &s)?.is_none_or(|(_, binding)| binding != before) {
            return drive::fail(tx, &current, &check_in::unavailable());
        }
        let saved = Saved {
            choice: choice(r),
            backups: run.backups.clone(),
            agent_choice: run.agent_choice.clone(),
            pool: run.pool.clone(),
            own: run.own_ai.clone(),
            check_in: run.check_in,
            limited: None,
            reset_at: None,
            reopen: Some(before.into()),
            reply_account: None,
            reply_history: None,
        };
        flow::set_json(tx, &run.id, "choice", &saved)?;
        tx.execute("UPDATE run_inputs SET turn=NULL WHERE run_id=? AND turn=?", params![run.id, run.turn])?;
        tx.execute("UPDATE runs SET turn_open=0 WHERE id=?", [&run.id])?;
        let title = format!("{} Trying again soon.", error.message);
        waits::on(
            tx,
            run,
            WaitKind::Provider,
            &format!("provider:{}", r.provider_id),
            &title,
            Some(tx.now + flow::patience(1)),
        )?;
        tx.advance::<RunMachine>(&run.id, RunEvent::Wait, Some(&title))?;
        flow::next(tx, &run.conversation_id)?;
        get(tx, &run.id)
    })?;
    live::signal(k, &now, None);
    Ok(())
}
