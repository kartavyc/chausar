//! Keep the review and the grant on the same workspace snapshot. A second
//! window may change a chat, an installation or an existing rule at any time.
use super::{
    ConversationKind, Ctx, Deserialize, JsonSchema, Op, RequestedTool, Result, Setup, agent, allowed,
    changed, conversation, owner,
};
use chausar_kernel::{
    Effect, Ms,
    policy::{self, Policy, PolicyInput, Rule, Scope},
};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewedToolChat {
    id: String,
    updated_at: Ms,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChatToolGrant {
    requested: RequestedTool,
    agent_updated_at: Ms,
    agent_name: String,
    // A new draft can have a recipient before it has a conversation.
    chat: Option<ReviewedToolChat>,
    server_updated_at: Ms,
    definition: String,
}

fn allow(c: Ctx, i: ChatToolGrant) -> Result<Policy> {
    owner(&c.actor)?;
    let ws = c.workspace()?;
    let pin = &i.requested;
    if c.approval().is_some() || matches!(pin.effect, Effect::Delete | Effect::Spend | Effect::Admin) {
        return Err(changed());
    }
    c.write(|tx| {
        let a = agent::in_workspace(tx, ws, &pin.agent_id)?;
        if a.name != i.agent_name || a.updated_at != i.agent_updated_at || a.hidden || !allowed(&a, &pin.tool)
        {
            return Err(changed());
        }
        if let Some(chat) = &i.chat {
            let d = conversation::in_workspace(tx, ws, &chat.id)?;
            if d.updated_at != chat.updated_at
                || d.kind == ConversationKind::Group
                || d.origin == "history_import"
                || d.state != conversation::ConversationState::Open
                || d.channel_state == Some(conversation::ConversationState::Archived)
                || d.agent_ids.as_slice() != std::slice::from_ref(&a.id)
            {
                return Err(changed());
            }
        }
        let server = tx.choices.ok_or_else(changed)?;
        (server.1)(tx, ws, pin, i.server_updated_at, &i.definition)?;
        let scope = Scope {
            agent_ids: vec![a.id],
            effects: vec![pin.effect],
            tools: vec![pin.tool.clone()],
            object_ids: vec![pin.access_id.clone()],
            ..Default::default()
        };
        if policy::list(tx, ws)?.iter().any(|p| {
            p.enabled
                && p.scope.agent_ids == scope.agent_ids
                && p.scope.tools == scope.tools
                && p.scope.workflow_ids.is_empty()
                && p.scope.recipients.is_empty()
                && p.scope.connectors.is_empty()
                && (p.scope.effects.is_empty() || p.scope.effects.contains(&pin.effect))
                && (p.scope.object_ids.is_empty() || p.scope.object_ids.contains(&pin.access_id))
        }) {
            return Err(changed());
        }
        policy::save(
            tx,
            ws,
            None,
            PolicyInput {
                title: format!("MCP · {} · {}", pin.tool, a.name),
                scope,
                rule: Rule::Allow,
                limits: Default::default(),
                enabled: true,
            },
            "owner",
        )
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "permissions.allow_chat_tool", "Allow a connected tool for one agent")
            .ui_only(),
        |c: Ctx, i: ChatToolGrant| async move { allow(c, i) },
    );
}
