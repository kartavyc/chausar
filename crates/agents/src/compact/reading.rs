//! The last measured reading for each agent's current selection.
use super::{choice_for, idle, pending, policy, prepare_from, reading_route, summary_budget};
use crate::{agent, conversation, message};
use chausar_kernel::{Ctx, Result};
use chausar_providers::ProviderHub;
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How full an agent's memory of a conversation is.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ContextUse {
    pub agent_id: String,
    pub provider_id: Option<String>,
    /// Only present when this connection overrides the workspace timing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_policy: Option<policy::ContextPolicy>,
    pub used_tokens: u64,
    /// Missing until the provider has said how much fits.
    pub window_tokens: Option<u64>,
    pub percent: Option<u32>,
    pub reported: bool,
    pub compact_next: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_limit: Option<String>,
    pub session: bool,
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationContext {
    pub agents: Vec<ContextUse>,
    pub policy: policy::ContextPolicy,
    pub can_compact: bool,
    pub can_compact_now: bool,
    /// A resumable reply at its limit must keep its full working context.
    #[serde(default)]
    pub summary_paused: bool,
    /// Binds a separate summary now or after the active reply to this connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_revision: Option<String>,
    /// Earlier messages, folded into a summary.
    pub summary: Option<String>,
    pub messages_summarised: u32,
}
pub(super) fn usage(c: &Ctx, id: &str) -> Result<ConversationContext> {
    let ws = c.workspace()?;
    let hub = c.k.ext::<ProviderHub>();
    c.read(|db| {
        let conv = conversation::in_workspace(db, ws, id)?;
        let deferred = super::deferred::pending(db, id)?.is_some();
        let history = pending(db, id)?;
        let guess = history.tokens() as u64;
        let mut q = db.prepare_cached(
            "SELECT provider_id,usage,compact_next,session IS NOT NULL FROM agent_sessions
             WHERE conversation_id=? AND agent_id=? ORDER BY updated_at DESC,provider_id",
        )?;
        let mut agents = Vec::with_capacity(conv.agent_ids.len());
        let mut bound = Vec::with_capacity(conv.agent_ids.len());
        let mut idle_client = None;
        for a in &conv.agent_ids {
            let agent = agent::in_workspace(db, ws, a)?;
            let choice = match &hub {
                Some(hub) => choice_for(db, hub, &conv, &agent)?,
                None => agent.ai(conv.choice.as_ref()),
            };
            let client = hub.as_ref().and_then(|hub| hub.resolve_in(db, ws, &choice).ok());
            let provider = client.as_ref().map(|r| r.provider_id.as_str()).or(choice.provider_id.as_deref());
            let route = client.as_ref().map(reading_route);
            let revision = agent::workspace_rules::applied_revision(db, a)?;
            let mut row = ContextUse { agent_id: a.clone(), provider_id: provider.map(str::to_owned), used_tokens: guess, compact_next: deferred,
                summary_limit: (!super::fits(&agent.profile.budget)).then(|| super::BUDGET_NOTE.to_string()), ..ContextUse::default() };
            if let Some(r) = &client {
                row.provider_policy = policy::override_for(db, ws, r)?;
            }
            let mut found = false;
            let mut rows = q.query(params![id, a])?;
            while let Some(saved) = rows.next()? {
                let saved_provider: String = saved.get(0)?;
                if provider.is_some_and(|p| p != saved_provider) {
                    continue;
                }
                found = true;
                let u: Value = chausar_kernel::json_col(saved, "usage")?;
                // Old rows lack a route. Keep their last report until a new turn
                // or explicit choice replaces it. New rows require the same client.
                if u["reading_route"].as_str().is_some_and(|stamp| route.as_deref() != Some(stamp))
                    || u["connection"].is_string() && u["connection"].as_str() != crate::session::destination(db, &saved_provider)?.as_deref()
                {
                    break;
                }
                row.compact_next |= row.summary_limit.is_none() && saved.get::<_, bool>(2)?;
                row.provider_id = Some(saved_provider);
                if u["workspace_rules_revision"].as_i64().unwrap_or(0) == revision {
                    row.session = saved.get(3)?;
                    row.apply(&u);
                }
                break;
            }
            bound.push((found, agent.profile.budget.tool_calls.is_none() && client.as_ref().is_none_or(|r| r.runtime.capabilities().compact)));
            if conv.agent_ids.len() == 1 && agent.state == agent::AgentState::Active {
                idle_client = client;
            }
            agents.push(row);
        }
        let direct = conv.state == conversation::ConversationState::Open
            && conv.agent_ids.len() == 1
            && conversation::direct_context(db, &conv)?;
        let window = agents.iter().find_map(|row| row.window_tokens).unwrap_or(0);
        let foldable = prepare_from(db, id, &history, None, 0, summary_budget(window))?.is_some();
        let summary_paused = idle::paused(db, id)?;
        let can_compact = !summary_paused && agents.iter().zip(bound).any(|(a, (found, native))| {
            found && a.summary_limit.is_none() && !a.compact_next && ((a.session && native) || foldable)
        });
        let eligible = direct && foldable && !deferred && !summary_paused && idle_client.is_some();
        let can_compact_now = eligible && !conversation::context_busy(db, &conv)?;
        let after_reply = eligible && !conv.active.is_empty() && !agents[0].compact_next;
        let idle_revision = idle_client.filter(|_| can_compact_now || after_reply)
            .map(|client| idle::revision(db, &conv, &client)).transpose()?;
        let floor = message::context_floor(db, id)?;
        let (summary, n) = db.query_row(
            "SELECT CASE WHEN summary_upto>=?2 THEN summary END, (SELECT count(*) FROM messages m WHERE m.conversation_id=c.id AND m.seq>?2 AND m.seq<=c.summary_upto) FROM conversations c WHERE id=?1",
            params![id, floor],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(ConversationContext { agents, policy: policy::read(db, ws)?, can_compact, can_compact_now, summary_paused, idle_revision, summary, messages_summarised: n })
    })
}

impl ContextUse {
    fn apply(&mut self, usage: &Value) {
        // The adapters can use zero for missing counts. A completed model
        // request here always includes at least the user's prompt.
        let positive = |k: &str| usage[k].as_u64().filter(|n| *n > 0);
        self.window_tokens = positive("context_window");
        if let Some(used) = positive("context_tokens") {
            self.reported = true;
            self.used_tokens = used;
            self.percent =
                self.window_tokens.map(|w| (u128::from(used) * 100 / u128::from(w)).min(100) as u32);
        }
        self.input_tokens = positive("input_tokens");
        self.cached_tokens = positive("cached_tokens");
        self.output_tokens = positive("output_tokens");
    }
}
