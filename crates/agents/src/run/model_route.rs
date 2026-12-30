//! The owner's choice stays on the agent. A quota fallback is held separately
//! until the primary actually answers.

use super::{Run, RunState, flow, get};
use crate::agent::Agent;
use chausar_kernel::{MINUTE, Ms, NewEvent, Result, Tx};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

const RETRY: Ms = 10 * MINUTE;

#[derive(Deserialize, Serialize)]
struct Held {
    preference: Choice,
    primary: Choice,
    backup: String,
    blocked_at: Ms,
    retry_at: Ms,
}

fn saved(db: &Connection, id: &str) -> Result<Option<Held>> {
    let raw: Option<String> = db
        .query_row("SELECT route FROM agent_ai_fallbacks WHERE agent_id=?", [id], |row| row.get(0))
        .optional()?;
    Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
}

pub(crate) fn current(db: &Connection, hub: &ProviderHub, a: &Agent) -> Result<Option<Choice>> {
    let Some(held) = saved(db, &a.id)? else { return Ok(None) };
    if a.required_ai.is_some()
        || a.profile.wait_for_ai
        || held.preference != crate::agent::ai_choice(&a.profile)
        || hub.resolve_in(db, &a.workspace_id, &held.preference).is_ok_and(|r| pick(&r) != held.primary)
    {
        return Ok(None);
    }
    Ok(backup(db, hub, a, &held)?.as_ref().map(pick))
}

fn backup(db: &Connection, hub: &ProviderHub, a: &Agent, held: &Held) -> Result<Option<Resolved>> {
    let Some(primary) = held.primary.provider_id.as_deref() else { return Ok(None) };
    hub.quota_backup(db, &a.workspace_id, &a.profile.fallbacks, primary, &held.backup)
}

fn save(tx: &Tx, id: &str, held: &Held) -> Result<()> {
    tx.execute(
        "INSERT INTO agent_ai_fallbacks(agent_id,route) VALUES(?,?) ON CONFLICT DO UPDATE SET route=excluded.route",
        params![id, serde_json::to_string(held)?],
    )?;
    Ok(())
}

pub(crate) fn clear(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM agent_ai_fallbacks WHERE agent_id=?", [id])?;
    Ok(())
}

/// Start a new provider session for the new settings. Keep the removal
/// bindings and any compaction request, and leave suspended work's session
/// with the run that still owns it.
pub(crate) fn detach_idle_sessions(tx: &Tx, id: &str) -> Result<()> {
    tx.execute(
        "UPDATE agent_sessions AS s SET session=NULL, seen_upto=0, usage='{}', updated_at=?2
         WHERE s.agent_id=?1
           AND EXISTS(SELECT 1 FROM conversations c WHERE c.id=s.conversation_id
                      AND c.kind IN ('direct','side') AND c.ai_choice IS NULL)
           AND NOT EXISTS(SELECT 1 FROM runs r WHERE r.agent_id=s.agent_id AND r.conversation_id=s.conversation_id
                          AND r.state IN ('working','checking','waiting','blocked'))",
        params![id, tx.now],
    )?;
    Ok(())
}

pub(crate) fn busy(tx: &Tx, id: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE agent_id=? AND state IN ('working','checking'))",
        [id],
        |row| row.get(0),
    )?)
}

pub(crate) fn schedule(tx: &Tx, id: &str, choice: &Choice) -> Result<()> {
    tx.execute(
        "INSERT INTO agent_next_ai(agent_id,choice) VALUES(?,?) ON CONFLICT DO UPDATE SET choice=excluded.choice",
        params![id, serde_json::to_string(choice)?],
    )?;
    Ok(())
}

pub(crate) fn cancel(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("DELETE FROM agent_next_ai WHERE agent_id=?", [id])?;
    Ok(())
}

pub(super) fn apply_in_chat(tx: &Tx, ws: &str, conversation: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT s.agent_id FROM agent_next_ai s JOIN runs r ON r.agent_id=s.agent_id
         WHERE r.conversation_id=? AND r.workspace_id=? GROUP BY s.agent_id",
    )?;
    let ids =
        q.query_map([conversation, ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        apply(tx, ws, &id)?;
    }
    Ok(())
}

/// Apply the saved owner choice before giving another request the floor.
/// Only queued work which explicitly follows the agent can take the edit.
pub(super) fn apply(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let next: Option<String> = tx.query_row(
        "SELECT s.choice FROM agent_next_ai s JOIN agents a ON a.id=s.agent_id WHERE a.workspace_id=? AND a.id=?",
        [ws, id],
        |row| row.get(0),
    ).optional()?;
    let Some(next) = next else { return Ok(()) };
    if busy(tx, id)? {
        return Ok(());
    }
    let mut a = crate::agent::in_workspace(tx, ws, id)?;
    let choice: Choice = serde_json::from_str(&next)?;
    crate::agent::set_ai(&mut a.profile, &choice);
    tx.execute(
        "UPDATE agents SET profile=?, updated_at=? WHERE id=?",
        params![serde_json::to_string(&a.profile)?, tx.now, id],
    )?;
    tx.execute(
        "UPDATE runs SET choice=json_set(choice,'$.provider_id',?2,'$.model',?3,'$.effort',json(?4),'$.agent_choice',json(?5))
         WHERE agent_id=?1 AND state='queued' AND json_type(choice,'$.agent_choice')='object'",
        params![id, choice.provider_id, choice.model, serde_json::to_string(&choice.effort)?, next],
    )?;
    cancel(tx, id)?;
    clear(tx, id)?;
    detach_idle_sessions(tx, id)?;
    crate::background_review::invalidate(tx, ws, Some(id))?;
    tx.emit(NewEvent::new(ws, "agents", "updated", id, json!({})))?;
    Ok(())
}

fn pick(r: &Resolved) -> Choice {
    Choice { provider_id: Some(r.provider_id.clone()), model: r.model.clone(), effort: r.effort }
}

/// Record the fallback only after the normal safe handover checks. A late
/// failure on a superseded route cannot change the owner's new choice.
pub(super) fn switched(
    tx: &Tx,
    hub: &ProviderHub,
    run: &Run,
    agent: &Agent,
    limited: Option<&Resolved>,
    to: &Resolved,
    retry_at: Option<Ms>,
) -> Result<()> {
    let Some(want) = &run.agent_choice else { return Ok(()) };
    if *want != crate::agent::ai_choice(&agent.profile) {
        return Ok(());
    }
    let previous = saved(tx, &agent.id)?.filter(|held| held.preference == *want);
    if let Some(from) = limited
        && hub
            .resolve_in(tx, &run.workspace_id, want)
            .is_ok_and(|r| r.client_id == from.client_id && pick(&r) == pick(from))
    {
        return save(
            tx,
            &agent.id,
            &Held {
                preference: want.clone(),
                primary: pick(from),
                backup: to.provider_id.clone(),
                blocked_at: tx.now,
                retry_at: retry_at.unwrap_or(tx.now + RETRY),
            },
        );
    }
    if let Some(mut held) = previous
        && run.choice.provider_id.as_deref() == Some(held.backup.as_str())
        && held.primary.provider_id.as_deref() != Some(to.provider_id.as_str())
    {
        held.backup = to.provider_id.clone();
        save(tx, &agent.id, &held)?;
    }
    Ok(())
}

/// Bind the effective route before the first turn. A trial uses ordinary
/// user work and its normal safety checks. Leasing it durably keeps other
/// chats on the backup and prevents a restart from immediately trying again.
pub(super) fn bind(tx: &Tx, hub: &ProviderHub, run: Run) -> Result<Run> {
    let Some(want) = &run.agent_choice else { return Ok(run) };
    if run.state != RunState::Working || run.turn != 0 || !run.tried.is_empty() || run.failures != 0 {
        return Ok(run);
    }
    let a = crate::agent::get(tx, &run.agent_id)?;
    if a.profile.wait_for_ai || *want != crate::agent::ai_choice(&a.profile) {
        return Ok(run);
    }
    if let Some(bound) = super::pool::bind(tx, hub, &run, &a)? {
        return Ok(bound);
    }
    let Some(mut held) = saved(tx, &a.id)?.filter(|held| held.preference == *want) else { return Ok(run) };
    let primary = hub.resolve_in(tx, &run.workspace_id, want).ok();
    if let Some(primary) = &primary {
        if pick(primary) != held.primary {
            clear(tx, &a.id)?;
            return Ok(run);
        }
        if tx.now >= held.retry_at && hub.review_available(tx, primary, tx.now)? {
            held.retry_at = tx.now + RETRY;
            save(tx, &a.id, &held)?;
            return Ok(run);
        }
    }
    let Some(backup) = backup(tx, hub, &a, &held)? else {
        return Ok(run);
    };
    if held.backup != backup.provider_id {
        held.backup.clone_from(&backup.provider_id);
        save(tx, &a.id, &held)?;
    }
    tx.execute(
        "UPDATE runs SET choice=json_set(choice,'$.provider_id',?2,'$.model',?3,'$.effort',json(?4)) WHERE id=?1",
        params![run.id, backup.provider_id, backup.model, serde_json::to_string(&backup.effort)?],
    )?;
    flow::set_json(tx, &run.id, "tried", &held.primary.provider_id.into_iter().collect::<Vec<_>>())?;
    get(tx, &run.id)
}

/// A successful turn on the same choice and current client is evidence even
/// if it came from an explicit chat override. Account detection and tests
/// are not turn outcomes and never enter here.
pub(super) fn answered(tx: &Tx, hub: &ProviderHub, run: &Run, r: &Resolved, began: Ms) -> Result<()> {
    let Some(held) = saved(tx, &run.agent_id)? else { return Ok(()) };
    if began > held.blocked_at
        && held.primary == pick(r)
        && hub
            .resolve_in(tx, &run.workspace_id, &held.preference)
            .is_ok_and(|current| current.client_id == r.client_id && pick(&current) == held.primary)
    {
        clear(tx, &run.agent_id)?;
    }
    Ok(())
}
