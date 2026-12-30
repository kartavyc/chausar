//! Multi-provider plan usage rings read strictly from actual provider backend probes.
//! Never accepts caller-supplied usage numbers; reads stored backend readings and enforces
//! a 5-minute paced refresh gate with immediate recheck once a limit window resets.

use super::{Desk, Look, store};
use crate::backend::Limit;
use chausar_kernel::{Code, Ctx, Effect, Error, MINUTE, Ms, Op, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const PLAN_PROVIDERS: &[&str] =
    &["codex", "claude", "cursor", "antigravity", "gemini-cli", "opencode", "copilot"];

const PACE_MS: Ms = 5 * MINUTE;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanUsageRing {
    pub provider_id: String,
    pub provider_name: String,
    pub checked_at: Option<Ms>,
    pub next_paced_check_at: Option<Ms>,
    pub five_hour: Option<Limit>,
    pub weekly: Option<Limit>,
    pub limits: Vec<Limit>,
    pub exhausted: bool,
    pub resets_at: Option<Ms>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanUsageQuery {
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshPlanUsageInput {
    pub id: String,
}

fn build_ring(id: &str, name: &str, checked_at: Option<Ms>, limits: Vec<Limit>) -> PlanUsageRing {
    let five_hour = limits
        .iter()
        .find(|l| {
            l.window_minutes == Some(300)
                || (l.window_minutes.is_none() && l.name.to_ascii_lowercase().starts_with("5-hour"))
        })
        .cloned();
    let weekly = limits
        .iter()
        .find(|l| l.window_minutes == Some(10_080) || l.name.to_ascii_lowercase().contains("week"))
        .cloned();
    let exhausted = limits.iter().any(|l| l.used_percent >= 100.0);
    let resets_at = limits
        .iter()
        .filter(|l| l.used_percent >= 100.0)
        .filter_map(|l| l.resets_at)
        .max()
        .or_else(|| limits.iter().filter_map(|l| l.resets_at).min());
    PlanUsageRing {
        provider_id: id.into(),
        provider_name: name.into(),
        checked_at,
        next_paced_check_at: checked_at.map(|t| t.saturating_add(PACE_MS)),
        five_hour,
        weekly,
        limits,
        exhausted,
        resets_at,
    }
}

/// Whether a paced usage read is due now (either 5 minutes passed or a limit window just reset).
pub fn is_read_due(checked_at: Option<Ms>, limits: &[Limit], now: Ms) -> bool {
    let Some(at) = checked_at else { return true };
    if now.saturating_sub(at) >= PACE_MS {
        return true;
    }
    limits.iter().any(|l| l.resets_at.is_some_and(|end| end > at && end <= now))
}

pub(super) fn register(s: &mut Setup, desk: Desk) {
    s.ops.add(
        Op::read("providers.plan_usage", "Show plan usage rings across AI providers")
            .describe("Returns actual saved weekly and 5-hour plan usage rings and reset times for connected plan providers.")
            .ui_only().owner_only().discover_when(Ctx::is_host_owner),
        |c: Ctx, i: PlanUsageQuery| async move {
            if !c.is_host_owner() || c.approval().is_some() || c.is_local_script() || c.model_request().is_some() {
                return Err(Error::new(Code::Denied, "Only the owner can read plan usage."));
            }
            c.read(|db| {
                let providers = store::list(db)?;
                let mut out = Vec::new();
                for p in providers {
                    let eligible = PLAN_PROVIDERS.contains(&p.id.as_str()) || p.codex_account.is_some();
                    if !eligible || !p.connected {
                        continue;
                    }
                    if let Some(only) = &i.id
                        && &p.id != only
                    {
                        continue;
                    }
                    out.push(build_ring(&p.id, &p.name, p.checked_at, p.limits));
                }
                Ok::<Vec<PlanUsageRing>, Error>(out)
            })
        },
    );

    s.ops.add(
        Op::new(Effect::Fetch, "providers.refresh_plan_usage", "Refresh plan usage rings")
            .describe("Queries the actual registered provider backend for fresh plan limits under a 5-minute paced read gate.")
            .ui_only().owner_only().discover_when(Ctx::is_host_owner),
        move |c: Ctx, i: RefreshPlanUsageInput| {
            let desk = desk.clone();
            async move {
                if !c.is_host_owner() || c.approval().is_some() || c.is_local_script() || c.model_request().is_some() {
                    return Err(Error::new(Code::Denied, "Only the owner can refresh plan usage."));
                }
                let p = c.read(|db| store::get(db, &i.id))?;
                if !PLAN_PROVIDERS.contains(&p.id.as_str()) && p.codex_account.is_none() {
                    return Err(Error::invalid("This provider does not track plan usage rings."));
                }
                let now = c.k.now();
                if is_read_due(p.checked_at, &p.limits, now) {
                    let updated = desk.look(&c.k, &p.id, Look::Check).await?;
                    return Ok::<PlanUsageRing, Error>(build_ring(
                        &updated.id,
                        &updated.name,
                        updated.checked_at,
                        updated.limits,
                    ));
                }
                Ok(build_ring(&p.id, &p.name, p.checked_at, p.limits))
            }
        },
    );
}
