//! Owner-reviewed inbox email rules for a single agent.

use super::{Policy, PolicyInput, Question, Rule, Scope, get, list, save};
use crate::address::{Address, calling_code_of};
use crate::{Actor, Code, Ctx, Effect, Error, Facts, Result, Tx};
use serde::{Deserialize, Serialize};

const ORIGIN: &str = "owner:agent-email";
const CHANNELS: [&str; 3] = ["gmail", "mail", "outlook"];
pub(crate) const TOOL: &str = "inbox.send";

/// Checks the current agent profile and, for a delivery, its original run authority.
pub struct AgentEmailAccess(pub fn(&Tx, &str, &str, Option<&str>) -> Result<bool>);

pub(super) fn is_scoped(policy: &Policy) -> bool {
    policy.origin == ORIGIN
}

fn exact(address: &str) -> Option<String> {
    let text = Address::parse(address, Some("email")).ok()?.text();
    // The review names a bare address. Do not resolve display names or strip tags or Gmail dots.
    let typed = address.trim().to_lowercase();
    (typed == text).then_some(text)
}

pub(super) fn matches(policy: &Policy, q: &Question) -> bool {
    q.tool == TOOL
        && q.effect == Effect::Send
        && q.workflow_id.is_none()
        && q.agent_id.is_some()
        && q.authors.iter().all(|a| Some(a.as_str()) == q.agent_id)
        && q.facts.recipients.is_empty()
        && q.facts.recipient.as_deref().and_then(exact).is_some_and(|a| policy.scope.recipients == [a])
}

pub(crate) fn create(ctx: &Ctx, tx: &Tx, ws: &str, mut p: PolicyInput) -> Result<Policy> {
    p.scope.connectors.sort_unstable();
    let s = &p.scope;
    let invalid = || Error::invalid("Choose one agent and a valid scope for this email rule.");
    let [agent] = s.agent_ids.as_slice() else { return Err(invalid()) };
    if !p.enabled
        || s.tools != [TOOL]
        || s.effects != [Effect::Send]
        || !s.workflow_ids.is_empty()
        || !s.object_ids.is_empty()
        || p.limits != super::Limits::default()
    {
        return Err(invalid());
    }
    let recipients = match (p.rule, s.connectors.as_slice(), s.recipients.as_slice()) {
        (Rule::Allow, [channel], [address]) if CHANNELS.contains(&channel.as_str()) => {
            vec![exact(address).ok_or_else(invalid)?]
        }
        (Rule::Ask, channels, []) if channels.iter().map(String::as_str).eq(CHANNELS) => vec![],
        _ => return Err(invalid()),
    };
    if !agent_can_send(ctx, tx, ws, agent, None)? {
        return Err(Error::not_found("agent", agent));
    }
    p.scope = Scope { recipients, ..p.scope };
    if let Some(same) = list(tx, ws)?
        .into_iter()
        .find(|old| is_scoped(old) && old.rule == p.rule && old.scope == p.scope && old.enabled)
    {
        return Ok(same);
    }
    save(tx, ws, None, p, ORIGIN)
}

pub(crate) fn belongs_to(p: &Policy, agent: &str) -> bool {
    is_scoped(p) && p.scope.agent_ids == [agent]
}

fn agent_can_send(ctx: &Ctx, tx: &Tx, ws: &str, agent: &str, run: Option<&str>) -> Result<bool> {
    let Some(check) = ctx.k.ext::<AgentEmailAccess>() else { return Ok(false) };
    (check.0)(tx, ws, agent, run)
}

/// The particular permission used to authorize a send. Only the engine sets it, and the queued
/// delivery keeps it so that taking away the permission also stops work waiting for quiet hours.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentEmailGrant {
    policy: String,
    agent: String,
    run: String,
    object: Option<String>,
}

impl AgentEmailGrant {
    pub(crate) fn used(tx: &Tx, q: &Question, actor: &Actor, id: Option<&str>) -> Result<Option<Self>> {
        if let (TOOL, Actor::Agent { agent_id, run_id }, Some(id)) = (q.tool, actor, id) {
            let p = get(tx, id)?;
            if p.rule != Rule::Allow || !is_scoped(&p) {
                return Ok(None);
            }
            return Ok(Some(Self {
                policy: id.into(),
                agent: agent_id.clone(),
                run: run_id.clone(),
                object: q.facts.object_id.clone(),
            }));
        }
        Ok(None)
    }

    /// Check the original permission and current restrictions against the actual delivery.
    pub fn check(&self, ctx: &Ctx, tx: &Tx, channel: &str, address: &str) -> Result<()> {
        let ws = ctx.workspace()?;
        let changed = || {
            Error::new(
                Code::Denied,
                "This agent’s email permission changed. Review the email before sending.",
            )
        };
        let facts = Facts {
            recipient: Some(address.into()),
            connector: Some(channel.into()),
            object_id: self.object.clone(),
            ..Facts::default()
        };
        let q = Question {
            workspace_id: ws,
            agent_id: Some(&self.agent),
            workflow_id: None,
            authors: &[],
            tool: TOOL,
            usual: Effect::Send,
            effect: Effect::Send,
            facts: &facts,
            autonomy: super::Autonomy::Prepare,
            timezone: "UTC",
        };
        let cc = calling_code_of(tx, ws)?;
        let live = |p: &Policy| p.enabled && p.limits.expires_at.is_none_or(|at| at > tx.now);
        let policies = list(tx, ws)?;
        let covered = policies.iter().any(|p| {
            p.id == self.policy
                && p.rule == Rule::Allow
                && belongs_to(p, &self.agent)
                && live(p)
                && p.covers(&q, cc.as_deref())
        });
        let restricted = policies
            .iter()
            .any(|p| p.rule != Rule::Allow && live(p) && p.may_judge(&q) && p.covers(&q, cc.as_deref()));
        if !covered || restricted || !agent_can_send(ctx, tx, ws, &self.agent, Some(&self.run))? {
            return Err(changed());
        }
        Ok(())
    }
}

pub(crate) fn owner(actor: &Actor) -> bool {
    matches!(actor, Actor::Owner | Actor::Person { role: crate::Role::Owner, .. })
}
