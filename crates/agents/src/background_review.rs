//! Owner consent and the shared limit for optional background model requests.
//! Both stay on this engine, outside workspace exports and generic settings.
use crate::{agent, brain};
use chausar_kernel::{
    Actor, Code, Ctx, DAY, Effect, Error, Money, Ms, NewEvent, Op, Result, Setup, Tx, base, hold, new_id,
};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Clone, Deserialize, Serialize)]
struct Consent {
    agent_id: String,
    identity: String,
    daily_limit: Money,
    proactive_messages: bool,
    #[serde(default)]
    reserve_percent: u8,
    #[serde(default)]
    suggest_in_chat: bool,
    /// A separate AI for automatic memory reviews. None uses the agent's own.
    #[serde(default)]
    memory_ai: Option<MemoryConsent>,
}

#[derive(Clone, Deserialize, Serialize)]
struct MemoryConsent {
    choice: Choice,
    identity: String,
}

#[derive(Default, Deserialize, Serialize)]
struct Settings {
    revision: String,
    consent: Option<Consent>,
}

#[derive(Default, Deserialize, Serialize)]
struct Day {
    utc: i64,
    micros: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadReviews {
    agent_id: Option<String>,
    /// A separate AI the owner is considering for memory reviews.
    #[serde(default)]
    memory_ai: Option<Choice>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetReviews {
    previous: String,
    /// None stops new reviews.
    enable: Option<EnableReviews>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EnableReviews {
    agent_id: String,
    seen: String,
    daily_limit: Money,
    allow_reviews: bool,
    proactive_messages: bool,
    /// Keep this percentage of each reported plan window for other work. Zero disables the reserve.
    #[serde(default)]
    reserve_percent: u8,
    /// Separate consent to post suggestions into opted-in chats.
    #[serde(default)]
    suggest_in_chat: bool,
    /// Separate consent to send finished replies to another account for memory reviews.
    /// None keeps them on the agent's own AI.
    #[serde(default)]
    memory_ai: Option<AllowMemoryAi>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AllowMemoryAi {
    /// An allowed account and one of its listed models, both named.
    choice: Choice,
    seen: String,
}

#[derive(Clone, Serialize, JsonSchema)]
struct ReviewSelection {
    provider: String,
    model: String,
    seen: String,
    remaining_percent: Option<u8>,
}

#[derive(Serialize, JsonSchema)]
struct ReviewStatus {
    revision: String,
    agent_id: Option<String>,
    daily_limit: Option<Money>,
    /// Reported cost plus the maximum for calls with unsettled or unknown usage.
    counted_micros: u64,
    proactive_messages: bool,
    reserve_percent: u8,
    suggest_in_chat: bool,
    needs_consent: bool,
    selection: Option<ReviewSelection>,
    memory_ai: MemoryAiStatus,
}

#[derive(Serialize, JsonSchema)]
struct MemoryAiStatus {
    /// The saved separate AI. None means the agent's own.
    choice: Option<Choice>,
    needs_consent: bool,
    /// The AI asked about, or the saved one. None when it cannot be used here.
    selection: Option<ReviewSelection>,
}

fn key(ws: &str, what: &str) -> String {
    format!("experiments.reviews.{what}.{}", hex::encode(Sha256::digest(ws)))
}

fn read(db: &Connection, ws: &str) -> Result<Settings> {
    Ok(base::setting(db, &key(ws, "consent"))?.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

fn day(db: &Connection, ws: &str, now: Ms) -> Result<Day> {
    let mut value: Day =
        base::setting(db, &key(ws, "day"))?.map(serde_json::from_value).transpose()?.unwrap_or_default();
    let utc = now.div_euclid(DAY);
    if utc > value.utc {
        value = Day { utc, micros: 0 };
    }
    Ok(value)
}

fn write_setting(tx: &Tx, key: &str, value: &impl Serialize) -> Result<()> {
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=?2,updated_at=?3",
        params![key, serde_json::to_string(value)?, tx.now],
    )?;
    Ok(())
}

fn set_day(tx: &Tx, ws: &str, day: &Day) -> Result<()> {
    write_setting(tx, &key(ws, "day"), day)
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage background reviews."));
    }
    c.workspace()
}

fn chosen(db: &Connection, hub: &ProviderHub, ws: &str, id: &str, now: Ms) -> Option<Resolved> {
    let a = agent::in_workspace(db, ws, id).ok()?;
    if a.hidden || a.state != agent::AgentState::Active {
        return None;
    }
    // Inheriting a default could silently restore an old grant after an A → B → A change.
    // One AI for every agent names both, and changing it withdraws consent.
    let choice = a.ai(None);
    if choice.provider_id.is_none() || choice.model.is_none() {
        return None;
    }
    bounded(hub.resolve_in(db, ws, &choice).ok()?, now)
}

fn bounded(r: Resolved, now: Ms) -> Option<Resolved> {
    let caps = r.runtime.capabilities();
    if caps.sessions || caps.executes {
        return None;
    }
    r.runtime.review_cost_bound(r.model.as_deref()?, 0, now)?;
    Some(r)
}

/// The named account and model, only while this workspace may use them. Never a default or a backup.
fn chosen_for_memory(
    db: &Connection,
    hub: &ProviderHub,
    ws: &str,
    pick: &Choice,
    now: Ms,
) -> Result<Option<Resolved>> {
    if pick.provider_id.is_none() || pick.model.is_none() {
        return Ok(None);
    }
    // One AI for every agent also covers what looks back at their work.
    if agent::required_ai::read(db, ws)?
        .is_some_and(|rule| rule.provider_id != pick.provider_id || rule.model != pick.model)
    {
        return Ok(None);
    }
    if hub.check_pick(db, ws, pick).is_err() {
        return Ok(None);
    }
    Ok(hub.resolve_in(db, ws, pick).ok().and_then(|r| bounded(r, now)))
}

fn identity(r: &Resolved) -> String {
    let values = json!([r.provider_id, r.client_id, r.model, r.effort]);
    hex::encode(Sha256::digest(values.to_string()))
}

pub(crate) fn source_key(r: &Resolved, conversation: &str) -> String {
    hex::encode(Sha256::digest(format!("{}:{conversation}", identity(r))))
}

fn consent_identity(db: &Connection, hub: &ProviderHub, r: &Resolved) -> Result<String> {
    let client = identity(r);
    Ok(match hub.review_account_revision(db, r)? {
        Some(change) => hex::encode(Sha256::digest(format!("{client}:{change}"))),
        None => client,
    })
}

/// Taking the account away from this workspace ends consent, even if it is allowed again later.
fn memory_identity(db: &Connection, hub: &ProviderHub, ws: &str, r: &Resolved) -> Result<String> {
    let revoked: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='providers' AND kind='access_revoked' AND entity_id=?",
        [ws, r.provider_id.as_str()],
        |row| row.get(0),
    )?;
    let values = json!(["memory", consent_identity(db, hub, r)?, revoked]);
    Ok(hex::encode(Sha256::digest(values.to_string())))
}

fn memory_selection(
    db: &Connection,
    hub: &ProviderHub,
    ws: &str,
    pick: &Choice,
    now: Ms,
) -> Result<Option<ReviewSelection>> {
    let Some(r) = chosen_for_memory(db, hub, ws, pick, now)? else { return Ok(None) };
    let seen = memory_identity(db, hub, ws, &r)?;
    let remaining_percent = hub.review_plan_remaining(db, &r, now)?;
    Ok(r.model.map(|model| ReviewSelection { provider: r.provider_name, model, seen, remaining_percent }))
}

fn selection(
    db: &Connection,
    hub: &ProviderHub,
    ws: &str,
    id: &str,
    now: Ms,
) -> Result<Option<ReviewSelection>> {
    let Some(r) = chosen(db, hub, ws, id, now) else { return Ok(None) };
    let seen = consent_identity(db, hub, &r)?;
    let remaining_percent = hub.review_plan_remaining(db, &r, now)?;
    Ok(r.model.map(|model| ReviewSelection { provider: r.provider_name, model, seen, remaining_percent }))
}

fn status(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    id: Option<&str>,
    memory: Option<&Choice>,
    now: Ms,
) -> Result<ReviewStatus> {
    let Settings { revision, consent } = read(db, ws)?;
    let hub = c.k.ext::<ProviderHub>();
    let select = |id: &str| match &hub {
        Some(hub) => selection(db, hub, ws, id, now),
        None => Ok(None),
    };
    let saved = match &consent {
        Some(p) => select(&p.agent_id)?,
        None => None,
    };
    let candidate = match id {
        Some(id) => select(id)?,
        None => saved.clone(),
    };
    let select_memory = |pick: &Choice| match &hub {
        Some(hub) => memory_selection(db, hub, ws, pick, now),
        None => Ok(None),
    };
    let saved_memory = consent.as_ref().and_then(|p| p.memory_ai.clone());
    let current_memory = match &saved_memory {
        Some(m) => select_memory(&m.choice)?,
        None => None,
    };
    let memory_ai = MemoryAiStatus {
        needs_consent: saved_memory
            .as_ref()
            .is_some_and(|m| current_memory.as_ref().is_none_or(|s| s.seen != m.identity)),
        choice: saved_memory.map(|m| m.choice),
        selection: match memory {
            Some(pick) => select_memory(pick)?,
            None => current_memory,
        },
    };
    let needs_consent = consent.as_ref().is_some_and(|p| saved.as_ref().is_none_or(|s| s.seen != p.identity));
    Ok(ReviewStatus {
        revision,
        counted_micros: day(db, ws, now)?.micros,
        proactive_messages: consent.as_ref().is_some_and(|p| p.proactive_messages) && !needs_consent,
        reserve_percent: consent.as_ref().map_or(0, |p| p.reserve_percent),
        suggest_in_chat: consent.as_ref().is_some_and(|p| p.suggest_in_chat) && !needs_consent,
        agent_id: consent.as_ref().map(|p| p.agent_id.clone()),
        daily_limit: consent.map(|p| p.daily_limit),
        needs_consent,
        selection: candidate,
        memory_ai,
    })
}

pub(crate) fn invalidate(tx: &Tx, ws: &str, agent_id: Option<&str>) -> Result<()> {
    let mut settings = read(tx, ws)?;
    if let Some(p) = settings.consent.as_mut().filter(|p| agent_id.is_none_or(|id| p.agent_id == id)) {
        p.identity.clear();
        p.proactive_messages = false;
        p.suggest_in_chat = false;
        settings.revision = new_id("review");
        save(tx, ws, &settings)?;
    }
    Ok(())
}

fn save(tx: &Tx, ws: &str, settings: &Settings) -> Result<()> {
    write_setting(tx, &key(ws, "consent"), settings)?;
    tx.emit(NewEvent::new(ws, "background_reviews", "changed", ws, json!({})))?;
    Ok(())
}

// Job payloads carry an opaque, per-work marker rather than the consent revision.
pub(crate) fn stamp(db: &Connection, ws: &str, agent: &str, work: &str) -> Result<Option<String>> {
    let s = read(db, ws)?;
    Ok(s.consent
        .filter(|p| p.agent_id == agent && !p.identity.is_empty())
        .map(|_| hex::encode(Sha256::digest(format!("{}:{work}", s.revision)))))
}

fn current(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    agent: &str,
    work: &str,
    expected: &str,
    now: Ms,
) -> Result<Option<(Consent, Resolved)>> {
    if base::workspace(db, ws)?.state != base::WorkspaceState::Active
        || hold::is_held(db, ws)?
        || stamp(db, ws, agent, work)?.as_deref() != Some(expected)
    {
        return Ok(None);
    }
    let Some(p) = read(db, ws)?.consent else { return Ok(None) };
    let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(None) };
    let Some(r) = chosen(db, &hub, ws, agent, now) else { return Ok(None) };
    Ok((consent_identity(db, &hub, &r)? == p.identity).then_some((p, r)))
}

pub(crate) fn allowed(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    agent: &str,
    work: &str,
    expected: &str,
    proactive: bool,
) -> Result<bool> {
    Ok(current(db, c, ws, agent, work, expected, c.k.now())?
        .is_some_and(|(p, _)| !proactive || p.proactive_messages))
}

/// Who may do a memory review: the separate AI the owner agreed to, or else the agent's own.
/// If the separate one is no longer allowed, nobody does it.
fn memory_client(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    p: &Consent,
    own: Resolved,
    now: Ms,
) -> Result<Option<Resolved>> {
    let Some(m) = &p.memory_ai else { return Ok(Some(own)) };
    let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(None) };
    let Some(r) = chosen_for_memory(db, &hub, ws, &m.choice, now)? else { return Ok(None) };
    Ok((memory_identity(db, &hub, ws, &r)? == m.identity).then_some(r))
}

/// Whether what a memory review found may still be saved.
pub(crate) fn memory_allowed(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    agent: &str,
    work: &str,
    expected: &str,
) -> Result<bool> {
    let now = c.k.now();
    let Some((p, own)) = current(db, c, ws, agent, work, expected, now)? else { return Ok(false) };
    Ok(memory_client(db, c, ws, &p, own, now)?.is_some())
}

pub(crate) fn suggestion_delivery(
    db: &Connection,
    c: &Ctx,
    ws: &str,
    agent: &str,
    chat: &str,
    expected: &str,
) -> Result<Option<bool>> {
    Ok(current(db, c, ws, agent, chat, expected, c.k.now())?.map(|(p, _)| p.suggest_in_chat))
}

/// Authorize the exact pinned client and reserve its maximum price in one write
/// transaction. The reservation survives cancellation, timeout and crashes.
pub(crate) async fn sample(
    c: &Ctx,
    thought: brain::Think,
    expected: &str,
    work: &str,
    valid: impl FnOnce(&Tx) -> Result<bool>,
) -> Result<Option<brain::Thought>> {
    sample_on(c, thought, expected, work, false, valid).await
}

/// The same request for a memory review, on the separate AI if the owner agreed to one.
/// `thought.choice` still names the AI that gave the replies.
pub(crate) async fn sample_memory(
    c: &Ctx,
    thought: brain::Think,
    expected: &str,
    work: &str,
    valid: impl FnOnce(&Tx) -> Result<bool>,
) -> Result<Option<brain::Thought>> {
    sample_on(c, thought, expected, work, true, valid).await
}

async fn sample_on(
    c: &Ctx,
    mut thought: brain::Think,
    expected: &str,
    work: &str,
    memory: bool,
    valid: impl FnOnce(&Tx) -> Result<bool>,
) -> Result<Option<brain::Thought>> {
    let ws = c.workspace()?;
    let Some(agent) = thought.agent_id.as_deref() else { return Ok(None) };
    // A bounded text request has exactly two messages, even for structured reviews.
    if let Some(schema) = &thought.schema {
        thought.prompt.push_str(&format!("\n\nAnswer with one JSON object matching this schema:\n{schema}"));
    }
    let Some((r, utc, reserved)) = c.write(|tx| {
        if c.cancel.is_cancelled() || !valid(tx)? {
            return Ok(None);
        }
        let Some((p, r)) = current(tx, c, ws, agent, work, expected, tx.now)? else { return Ok(None) };
        // The caller pins the account and model that last handled the source.
        let (Some(model), Some(limit)) = (r.model.as_deref(), u64::try_from(p.daily_limit.minor).ok()) else {
            return Ok(None);
        };
        if thought.choice.provider_id.as_deref() != Some(&r.provider_id)
            || !thought
                .choice
                .model
                .as_deref()
                .is_some_and(|answered| r.runtime.review_model_matches(model, answered))
        {
            return Ok(None);
        }
        let r = if memory {
            let Some(r) = memory_client(tx, c, ws, &p, r, tx.now)? else { return Ok(None) };
            r
        } else {
            r
        };
        let Some(model) = r.model.as_deref() else { return Ok(None) };
        let bytes = thought.prompt.len().saturating_add(thought.system.len());
        let Some(reserved) = r.runtime.review_cost_bound(model, bytes, tx.now) else { return Ok(None) };
        let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(None) };
        if !hub.review_available(tx, &r, tx.now)? {
            return Ok(None);
        }
        if p.reserve_percent > 0
            && hub.review_plan_remaining(tx, &r, tx.now)?.is_none_or(|left| left <= p.reserve_percent)
        {
            return Ok(None);
        }
        let mut usage = day(tx, ws, tx.now)?;
        if usage.micros.saturating_add(reserved) > limit * 10_000 {
            return Ok(None);
        }
        usage.micros += reserved;
        set_day(tx, ws, &usage)?;
        Ok(Some((r, usage.utc, reserved)))
    })?
    else {
        return Ok(None);
    };

    let (answer, cost) = brain::background(c, thought, r.clone()).await?;
    if let Some(cost) = cost {
        c.write(|tx| {
            let mut usage = day(tx, ws, tx.now)?;
            if usage.utc == utc {
                usage.micros = usage.micros.saturating_sub(reserved).saturating_add(cost);
                set_day(tx, ws, &usage)?;
            }
            Ok(())
        })?;
    }
    Ok((answer.by.provider.as_deref() == Some(&r.provider_id)
        && r.model
            .as_deref()
            .zip(answer.by.model.as_deref())
            .is_some_and(|(selected, answered)| r.runtime.review_model_matches(selected, answered)))
    .then_some(answer))
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.background_reviews", "See background review settings").ui_only().owner_only(),
        |c: Ctx, i: ReadReviews| async move {
            let ws = owner(&c)?;
            c.read(|db| status(db, &c, ws, i.agent_id.as_deref(), i.memory_ai.as_ref(), c.k.now()))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_background_reviews", "Change background review settings")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetReviews| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                if read(tx, ws)?.revision != i.previous {
                    return Err(Error::conflict(
                        "Background review settings changed. Check them and try again.",
                    ));
                }
                let consent = if let Some(p) = i.enable {
                    if !p.allow_reviews
                        || p.daily_limit.currency != "USD"
                        || !(1..=100_000).contains(&p.daily_limit.minor)
                    {
                        return Err(Error::invalid(
                            "Agree to background reviews and set a daily limit in US dollars.",
                        ));
                    }
                    if p.reserve_percent > 100 {
                        return Err(Error::invalid("Check the current choice and try again.")
                            .detail("reserve_percent must be between 0 and 100"));
                    }
                    let hub = c.k.ext::<ProviderHub>();
                    let changed = || {
                        Error::conflict(
                            "The agent or its AI changed. Review the current choice and agree again.",
                        )
                    };
                    let selected = match &hub {
                        Some(hub) => selection(tx, hub, ws, &p.agent_id, tx.now)?,
                        None => None,
                    };
                    let selected = selected.filter(|s| s.seen == p.seen).ok_or_else(changed)?;
                    let memory_ai = match p.memory_ai {
                        Some(m) => {
                            let found = match &hub {
                                Some(hub) => memory_selection(tx, hub, ws, &m.choice, tx.now)?,
                                None => None,
                            };
                            let found = found.filter(|s| s.seen == m.seen).ok_or_else(changed)?;
                            Some(MemoryConsent { choice: m.choice, identity: found.seen })
                        }
                        None => None,
                    };
                    Some(Consent {
                        agent_id: p.agent_id,
                        identity: selected.seen,
                        daily_limit: p.daily_limit,
                        proactive_messages: p.proactive_messages,
                        reserve_percent: p.reserve_percent,
                        suggest_in_chat: p.suggest_in_chat,
                        memory_ai,
                    })
                } else {
                    None
                };
                save(tx, ws, &Settings { revision: new_id("review"), consent })?;
                status(tx, &c, ws, None, None, tx.now)
            })
        },
    );
}
