//! Only a direct owner action or an exact one-time approval can ask for
//! additional input. A standing grant alone cannot authorize a follow-up.
use super::*;
use chausar_kernel::approval::{self, ApprovalState};
use rmcp::model::CallToolRequest;

#[derive(Clone, Serialize, JsonSchema)]
pub(super) struct McpFormWrite {
    pub(super) effect: Effect,
    // Display the exact scalar values, including quotes and large integers.
    arguments: BTreeMap<String, String>,
}

pub(super) fn review(c: &Ctx, s: &McpServer, t: &McpTool, request: &CallToolRequest) -> Option<McpFormWrite> {
    if !matches!(t.effect, Effect::Write | Effect::Send | Effect::Publish)
        || t.hint.as_deref() == Some("destructive")
        || t.name == email::BATCH
        || request.params.name.as_ref() != t.name.as_str()
        || c.saved_signins_access().is_some()
    {
        return None;
    }
    let args = request.params.arguments.as_ref()?;
    if !c.is_host_owner() {
        // Recovery can only suppress a repeated approved dispatch when the
        // original operation has an external receipt.
        if !t.effect.leaves_chausar() {
            return None;
        }
        let id = c.approval()?;
        let req = c.read(|db| approval::get(db, id)).ok()?;
        if req.state != ApprovalState::Approved
            || req.actor != c.actor
            || req.workspace_id != s.workspace_id
            || req.tool != t.tool
            || req.effect != t.effect
            || req.facts.bound.is_none()
            || req.facts.object_id != t.access_id
            || req.input.as_object() != Some(args)
        {
            return None;
        }
    }
    // Do not truncate the request, expose credentials, or flatten nested
    // actions into a misleading preview. Decline if it cannot be shown.
    if args.len() > 12 {
        return None;
    }
    let mut arguments = BTreeMap::new();
    for (key, value) in args {
        if !fields::safe_name(key)
            || value.is_object()
            || value.is_array()
            || value
                .as_str()
                .is_some_and(|v| !fields::label(v, 1024) || chausar_kernel::shown::mark(v).is_some())
        {
            return None;
        }
        arguments.insert(key.clone(), value.to_string());
    }
    Some(McpFormWrite { effect: t.effect, arguments })
}

pub(super) async fn check_program(c: &Ctx, call: &Call, client: &Client) -> Result<()> {
    let s = c.read(|db| get(db, &call.workspace, &call.server_id))?;
    if s.event_epoch != call.epoch || !s.available() || call.stop.is_cancelled() || c.cancel.is_cancelled() {
        return Err(gone());
    }
    if !matches!(s.transport, Transport::Stdio { .. }) {
        return Ok(());
    }
    let place = crate::mcp_place::here(c, &s).await;
    if crate::mcp_place::binds_tool_approval(&s) {
        let fingerprint = crate::mcp_place::program_fingerprint(&place).ok_or_else(gone)?;
        if client.service().program.as_ref() != Some(&fingerprint) {
            return Err(gone());
        }
    } else {
        crate::mcp_place::check(c, &s, &place)?;
    }
    Ok(())
}
