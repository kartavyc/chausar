//! Shared text is resolved at each turn, never copied into profiles or agent exports.
use super::{Agent, in_workspace};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx, base, forget::Who};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const LEAD_STYLE: &str = "Calm, direct and practical. Leads with the result.";

#[derive(Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceGuidance {
    pub instructions: String,
    pub personality: String,
}

impl WorkspaceGuidance {
    pub fn from_settings(settings: &Value) -> Self {
        let text = |key: &str| settings[key].as_str().unwrap_or_default().to_owned();
        Self { instructions: text("instructions"), personality: text("personality") }
    }

    // Older workspaces already have the built-in sentence saved on Chausar.
    // The same sentence on a specialist is an explicit choice.
    fn inherits(&self, a: &Agent) -> bool {
        let own = &a.profile.personality;
        !self.personality.trim().is_empty() && (own.trim().is_empty() || a.lead && own == LEAD_STYLE)
    }

    pub fn style<'a>(&'a self, a: &'a Agent) -> &'a str {
        if self.inherits(a) { &self.personality } else { &a.profile.personality }
    }

    fn validate(&self) -> Result<()> {
        if self.personality.chars().count() > 1200 || self.instructions.chars().count() > 6000 {
            return Err(Error::invalid(
                "Keep the reply style within 1,200 characters and the instructions within 6,000.",
            ));
        }
        for text in [&self.instructions, &self.personality] {
            if !crate::redact::safe_to_share(text)
                || text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
            {
                return Err(Error::invalid("Use plain text without hidden controls, passwords or keys."));
            }
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetAgentGuidance {
    agent_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct AgentGuidance {
    workspace_id: String,
    shared: WorkspaceGuidance,
    /// With an agent selected, whether its next turn uses the shared reply style.
    inherits_style: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAgentGuidance {
    workspace_id: String,
    expected: WorkspaceGuidance,
    shared: WorkspaceGuidance,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner can manage shared agent instructions and style.",
        ));
    }
    c.workspace()
}

fn write(tx: &Tx, ws: &str, shared: &WorkspaceGuidance) -> Result<()> {
    tx.execute(
        "UPDATE workspaces SET settings=json_set(settings,'$.instructions',?,'$.personality',?),updated_at=? WHERE id=?",
        params![shared.instructions, shared.personality, tx.now, ws],
    )?;
    tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
    Ok(())
}

pub(crate) fn forget(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    let mut shared = WorkspaceGuidance::from_settings(&base::workspace(tx, ws)?.settings);
    let mut changed = false;
    for text in [&mut shared.instructions, &mut shared.personality] {
        if let Some(cleared) = who.text(text) {
            *text = cleared;
            changed = true;
        }
    }
    if changed {
        write(tx, ws, &shared)?;
    }
    Ok(())
}

fn save(c: &Ctx, mut i: SetAgentGuidance) -> Result<WorkspaceGuidance> {
    let ws = owner(c)?;
    i.shared.instructions = i.shared.instructions.trim().to_owned();
    i.shared.personality = i.shared.personality.trim().to_owned();
    i.shared.validate()?;
    c.write(|tx| {
        if ws != i.workspace_id
            || WorkspaceGuidance::from_settings(&base::workspace(tx, ws)?.settings) != i.expected
        {
            return Err(Error::conflict(
                "Shared instructions or style changed. Reopen them to check the latest text.",
            ));
        }
        if i.shared != i.expected {
            write(tx, ws, &i.shared)?;
        }
        Ok(i.shared)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.guidance", "See shared agent instructions and style").ui_only(),
        |c: Ctx, i: GetAgentGuidance| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let shared = WorkspaceGuidance::from_settings(&base::workspace(db, ws)?.settings);
                let agent = i.agent_id.map(|id| in_workspace(db, ws, &id)).transpose()?;
                let inherits_style = agent.as_ref().map(|a| shared.inherits(a));
                Ok(AgentGuidance { workspace_id: ws.into(), shared, inherits_style })
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_guidance", "Change shared agent instructions and style").ui_only(),
        |c: Ctx, i: SetAgentGuidance| async move { save(&c, i) },
    );
}
