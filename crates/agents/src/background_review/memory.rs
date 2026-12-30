//! One named account, with no fallback. Compare identical text requests using
//! the adapter's enforceable USD limits. Recheck the real size at reservation.
use super::*;

const EXAMPLE_BYTES: usize = 16_000;

#[derive(Clone, Serialize, JsonSchema)]
pub(crate) struct ReviewComparison {
    provider_id: String,
    input_bytes: usize,
    agent_micros: u64,
    review_micros: u64,
}

pub(super) struct Pick {
    pub client: Resolved,
    pub seen: String,
    comparison: Option<ReviewComparison>,
}

impl Pick {
    pub fn selection(self, db: &Connection, hub: &ProviderHub, now: Ms) -> Result<ReviewSelection> {
        let r = self.client;
        let remaining_percent = hub.review_plan_remaining(db, &r, now)?;
        Ok(ReviewSelection {
            provider: r.provider_name,
            model: r.model.unwrap_or_default(),
            seen: self.seen,
            remaining_percent,
            comparison: self.comparison,
        })
    }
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

fn lower_cost(
    db: &Connection,
    hub: &ProviderHub,
    ws: &str,
    agent: &str,
    scope: &Choice,
    now: Ms,
) -> Result<Option<Pick>> {
    // No empty scope, inherited account, model override or thinking override.
    if scope.provider_id.is_none()
        || scope.model.is_some()
        || scope.effort.is_some()
        || agent::required_ai::read(db, ws)?.is_some()
    {
        return Ok(None);
    }
    let Some(own) = chosen(db, hub, ws, agent, now) else { return Ok(None) };
    let Some(model) = &own.model else { return Ok(None) };
    if !hub.review_models(db, &own, now)?.contains(model) {
        return Ok(None);
    }
    let Some(agent_micros) = own.runtime.review_cost_bound(model, EXAMPLE_BYTES, now) else {
        return Ok(None);
    };
    let Ok(account) = hub.resolve_in(db, ws, scope) else { return Ok(None) };
    let caps = account.runtime.capabilities();
    if caps.sessions || caps.executes {
        return Ok(None);
    }
    // Stable even if catalogue order changes. A missing price never means free.
    let best = hub
        .review_models(db, &account, now)?
        .into_iter()
        .filter_map(|id| {
            let price = account.runtime.review_cost_bound(&id, EXAMPLE_BYTES, now)?;
            (price < agent_micros).then_some((price, id))
        })
        .min();
    let Some((review_micros, id)) = best else { return Ok(None) };
    let pick = Choice { model: Some(id), ..scope.clone() };
    let Some(client) = chosen_for_memory(db, hub, ws, &pick, now)? else { return Ok(None) };
    if client.client_id != account.client_id {
        return Ok(None);
    }
    let comparison = ReviewComparison {
        provider_id: client.provider_id.clone(),
        input_bytes: EXAMPLE_BYTES,
        agent_micros,
        review_micros,
    };
    // Bind consent to both accounts (including revocations), the chosen model
    // and the price shown. A new winner needs a new decision by the owner.
    let values = json!([
        "lower_cost",
        ws,
        agent,
        memory_identity(db, hub, ws, &own)?,
        memory_identity(db, hub, ws, &client)?,
        own.provider_name,
        client.provider_name,
        comparison
    ]);
    let seen = hex::encode(Sha256::digest(values.to_string()));
    Ok(Some(Pick { client, seen, comparison: Some(comparison) }))
}

pub(super) fn resolve(
    db: &Connection,
    hub: &ProviderHub,
    ws: &str,
    agent: &str,
    choice: &Choice,
    automatic: bool,
    now: Ms,
) -> Result<Option<Pick>> {
    if automatic {
        return lower_cost(db, hub, ws, agent, choice, now);
    }
    let Some(client) = chosen_for_memory(db, hub, ws, choice, now)? else { return Ok(None) };
    let seen = memory_identity(db, hub, ws, &client)?;
    Ok(Some(Pick { client, seen, comparison: None }))
}

pub(super) fn agreed(
    db: &Connection,
    hub: &ProviderHub,
    ws: &str,
    agent: &str,
    m: &MemoryConsent,
    now: Ms,
) -> Result<Option<Pick>> {
    Ok(resolve(db, hub, ws, agent, &m.choice, m.lower_cost, now)?.filter(|p| p.seen == m.identity))
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct ClearReview {
    pub key: Option<String>,
    selection: Option<ReviewSelection>,
}

/// A distinct owner action. Never reinterpret an ordinary manual review key
/// as permission to send a batch to a different account, or vice versa.
pub(crate) fn before_clear(
    db: &Connection,
    c: &Ctx,
    agent: &str,
    chat: &str,
    source: &Choice,
    batch_key: &str,
) -> Result<Option<ClearReview>> {
    let ws = c.workspace()?;
    let Some(p) = read(db, ws)?.consent.filter(|p| p.agent_id == agent) else { return Ok(None) };
    let Some(m) = p.memory_ai.filter(|m| m.lower_cost) else { return Ok(None) };
    let paused = Some(ClearReview { key: None, selection: None });
    let Some(stamp) = stamp(db, ws, agent, chat)? else { return Ok(paused) };
    let now = c.k.now();
    let Some((_, own)) = current(db, c, ws, agent, chat, &stamp, now)? else { return Ok(paused) };
    if !source_matches(&own, source) {
        return Ok(paused);
    }
    let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(paused) };
    let Some(pick) = agreed(db, &hub, ws, agent, &m, now)? else { return Ok(paused) };
    let key = hex::encode(Sha256::digest(format!("clear:{batch_key}:{stamp}:{}", pick.seen)));
    Ok(Some(ClearReview { key: Some(key), selection: Some(pick.selection(db, &hub, now)?) }))
}
