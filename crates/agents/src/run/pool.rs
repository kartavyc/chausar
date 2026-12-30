//! The owner may delegate the first login choice for a new direct chat.
//! The permission stays on this host. The resulting choice belongs to that
//! chat, including after a restart or a change in the usual AI.
use super::{Run, RunKind, check_in::Saved, flow, get};
use crate::agent::{self, Agent, AgentState};
use chausar_kernel::{Actor, ById, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx, hold, new_id};
use chausar_providers::{Choice, ProviderHub, Resolved, hub::PoolMember};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize)]
struct Grant {
    generation: String,
    // In review order. The first is the usual account, never an implicit replacement.
    reviewed: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct PrimaryLogin {
    choice: Choice,
    name: String,
    account: Option<String>,
    revision: String,
    remaining: Option<u16>,
    approved: bool,
}

#[derive(Serialize, JsonSchema)]
struct AgentPool {
    revision: String,
    enabled: bool,
    available: bool,
    logins: Vec<PrimaryLogin>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAgentPool {
    id: String,
    revision: String,
    /// Include the usual account first. An empty list turns selection off.
    reviewed: Vec<String>,
}

fn key(ws: &str, agent: &str) -> String {
    format!("account:primary-pool:{ws}:{agent}")
}

fn grant(db: &Connection, ws: &str, agent: &str) -> Result<Option<Grant>> {
    let raw: Option<String> =
        db.query_row("SELECT value FROM settings WHERE key=?", [key(ws, agent)], |r| r.get(0)).optional()?;
    Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.is_local_script() || c.model_request().is_some() || c.approval().is_some() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can review AI accounts for new chats.",
        ));
    }
    c.workspace()
}

fn available(db: &Connection, a: &Agent) -> Result<bool> {
    Ok(a.state == AgentState::Active
        && !a.hidden
        && !a.profile.wait_for_ai
        && a.next_ai.is_none()
        && a.required_ai.is_none()
        && agent::ai_choice(&a.profile) == Choice::default()
        && !hold::is_held(db, &a.workspace_id)?)
}

fn review(c: &Ctx, db: &Connection, id: &str) -> Result<AgentPool> {
    let ws = owner(c)?;
    let a = agent::in_workspace(db, ws, id)?;
    let grant = grant(db, ws, id)?;
    let available = available(db, &a)?;
    let members = match c.k.ext::<ProviderHub>() {
        Some(hub) => hub.primary_pool(db, ws)?,
        None => vec![],
    };
    let identities: Vec<_> = members.iter().map(|m| &m.revision).collect();
    let seen = (ws, id, &a.name, available, &grant, &identities);
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&seen)?));
    let enabled = grant.as_ref().is_some_and(|g| !g.reviewed.is_empty());
    let same_default = grant.as_ref().and_then(|g| g.reviewed.first()) == identities.first().copied();
    let logins = members
        .into_iter()
        .map(|m| PrimaryLogin {
            approved: same_default && grant.as_ref().is_some_and(|g| g.reviewed.contains(&m.revision)),
            choice: m.choice,
            name: m.name,
            account: m.account,
            revision: m.revision,
            remaining: m.remaining,
        })
        .collect();
    Ok(AgentPool { revision, enabled, available, logins })
}

pub(super) fn changed() -> Error {
    Error::conflict("The AI account or address changed. Choose the AI again.")
        .recovery("Review the accounts in the agent’s settings or choose an AI in this chat.")
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.ai_pool", "Review accounts for new chats").ui_only().owner_only(),
        |c: Ctx, i: ById| async move { c.read(|db| review(&c, db, &i.id)) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_ai_pool", "Choose accounts for new chats").ui_only().owner_only(),
        |c: Ctx, i: SetAgentPool| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let current = review(&c, tx, &i.id)?;
                if current.revision != i.revision {
                    return Err(changed());
                }
                let key = key(ws, &i.id);
                if !i.reviewed.is_empty() {
                    let ordered: Vec<_> = current
                        .logins
                        .iter()
                        .filter(|m| i.reviewed.contains(&m.revision))
                        .map(|m| &m.revision)
                        .collect();
                    if !current.available
                        || i.reviewed.len() < 2
                        || current.logins.first().map(|m| &m.revision) != i.reviewed.first()
                        || ordered != i.reviewed.iter().collect::<Vec<_>>()
                    {
                        return Err(changed());
                    }
                }
                // Keep a new generation even when disabled. An old review must
                // not re-enable accounts after another window turned them off.
                let saved = Grant { generation: new_id("pool"), reviewed: i.reviewed };
                tx.execute(
                    "INSERT OR REPLACE INTO settings(key,value,updated_at) VALUES(?,?,?)",
                    params![key, serde_json::to_string(&saved)?, tx.now],
                )?;
                tx.emit(NewEvent::new(ws, "agents", "updated", &i.id, json!({})))?;
                review(&c, tx, &i.id)
            })
        },
    );
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum Route {
    /// Enabling a pool never changes a request that was already waiting.
    Offered(String),
    Bound {
        revision: String,
        opening: Option<String>,
    },
}

pub(super) fn admit(tx: &Tx, ws: &str, chat: &str, agent: &str, saved: &mut Saved) -> Result<()> {
    if saved.agent_choice == Some(Choice::default()) {
        saved.pool =
            grant(tx, ws, agent)?.filter(|g| !g.reviewed.is_empty()).map(|g| Route::Offered(g.generation));
    } else if saved.agent_choice.is_none() && saved.backups.is_none() {
        let revision: Option<String> = tx.query_row(
            "SELECT ai_choice->>'$.pool_revision' FROM conversations WHERE workspace_id=? AND id=?",
            [ws, chat],
            |r| r.get(0),
        )?;
        if let Some(revision) = revision {
            saved.pool = Some(Route::Bound { revision, opening: None });
            saved.backups = Some(vec![]);
        }
    }
    Ok(())
}

fn fresh(tx: &Tx, run: &Run) -> Result<bool> {
    if run.actor != Actor::Owner
        || run.kind != RunKind::Chat
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.goal.is_some()
        || run.resumes != 0
        || crate::queue::request::restricted(tx, &run.id)?
        || crate::queue::browser_excerpt::key(tx, &run.id)?.is_some()
    {
        return Ok(false);
    }
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM conversations c JOIN messages m ON m.conversation_id=c.id
          JOIN run_inputs i ON i.ref=m.id AND i.run_id=?1 AND i.kind='message'
         WHERE c.id=?2 AND c.workspace_id=?3 AND c.kind='direct' AND c.origin='owner'
           AND c.state='open' AND c.channel_id IS NULL AND c.parent_id IS NULL AND c.routine_run_id IS NULL
           AND c.ai_choice IS NULL AND c.next_ai IS NULL AND c.summary IS NULL AND c.summary_upto=0
           AND m.sender='owner' AND m.state='complete' AND m.reply_to IS NULL AND m.workspace_id=?3
           AND (SELECT count(*) FROM conversation_agents WHERE conversation_id=c.id)=1
           AND EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id=?4)
           AND NOT EXISTS(SELECT 1 FROM messages WHERE conversation_id=c.id AND id<>m.id)
           AND NOT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=?1 AND id<>i.id)
           AND NOT EXISTS(SELECT 1 FROM runs WHERE conversation_id=c.id AND id<>?1)
           AND NOT EXISTS(SELECT 1 FROM agent_sessions WHERE conversation_id=c.id)",
        )?
        .exists(params![run.id, run.conversation_id, run.workspace_id, run.agent_id])?)
}

fn select(members: Vec<PoolMember>, grant: &Grant) -> Result<PoolMember> {
    if members.first().map(|m| &m.revision) != grant.reviewed.first() {
        return Err(changed());
    }
    // Earlier review order wins ties. Missing, expired and exhausted readings
    // cannot start a chat, even when the account is the usual one.
    members
        .into_iter()
        .filter(|m| grant.reviewed.contains(&m.revision) && m.remaining.is_some_and(|n| n > 0))
        .reduce(|best, next| if next.remaining > best.remaining { next } else { best })
        .ok_or_else(no_room)
}

fn no_room() -> Error {
    Error::conflict("No approved AI account has a current limit with room left.")
        .recovery("Refresh the limits in AI settings and start a new chat, or choose an AI here.")
}

pub(super) fn bind(tx: &Tx, hub: &ProviderHub, run: &Run, a: &Agent) -> Result<Option<Run>> {
    let Some(Route::Offered(generation)) = &run.pool else { return Ok(None) };
    let ws = &run.workspace_id;
    if !available(tx, a)? || !fresh(tx, run)? {
        return Ok(None);
    }
    let Some(g) = grant(tx, ws, &a.id)? else { return Ok(None) };
    if *generation != g.generation {
        return Err(changed());
    }
    let chosen = select(hub.primary_pool(tx, ws)?, &g)?;
    let mut pinned = serde_json::to_value(&chosen.choice)?;
    pinned["pool_revision"] = json!(chosen.revision);
    tx.execute(
        "UPDATE conversations SET ai_choice=?,updated_at=? WHERE id=? AND workspace_id=?",
        params![pinned.to_string(), tx.now, run.conversation_id, ws],
    )?;
    let saved = Saved {
        choice: chosen.choice,
        backups: Some(vec![]),
        pool: Some(Route::Bound { revision: chosen.revision, opening: Some(g.generation) }),
        ..Default::default()
    };
    flow::set_json(tx, &run.id, "choice", &saved)?;
    tx.emit(NewEvent::new(ws, "conversations", "updated", &run.conversation_id, json!({})))?;
    get(tx, &run.id).map(Some)
}

pub(super) fn bound(run: &Run) -> bool {
    matches!(run.pool, Some(Route::Bound { .. }))
}

pub(super) fn check(db: &Connection, hub: &ProviderHub, run: &Run, r: &Resolved, prompt: bool) -> Result<()> {
    let Some(Route::Bound { revision, opening }) = &run.pool else { return Ok(()) };
    let ws = &run.workspace_id;
    let login = hub.checked_pool_pick(db, ws, r).ok_or_else(changed)?;
    if hold::is_held(db, ws)? || login.choice != run.choice || login.revision != *revision {
        return Err(changed());
    }
    let a = agent::in_workspace(db, ws, &run.agent_id)?;
    if a.state != AgentState::Active || a.required_ai.is_some() {
        return Err(changed());
    }
    // Opening increments the turn before dispatch. A later tool reply on the
    // same run keeps its account even after the initial reading expires.
    if let Some(generation) = opening
        && (run.turn == 0 || (run.turn == 1 && run.turn_open))
    {
        if prompt && login.remaining.is_none_or(|left| left == 0) {
            return Err(no_room());
        }
        let g = grant(db, ws, &a.id)?.ok_or_else(changed)?;
        if g.generation != *generation || !available(db, &a)? || !g.reviewed.contains(revision) {
            return Err(changed());
        }
    }
    Ok(())
}
