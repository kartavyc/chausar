//! Only the selected account may satisfy an explicit tool request. The
//! catalogue access ID changes with the definition or account, and a change
//! to the owner's effect classification also invalidates a selection.
use super::{McpServer, McpTool, get, list};
use chausar_kernel::tool_choice::{RequestedTool, RunTool, changed};
use chausar_kernel::{Actor, Ctx, Result, rusqlite::Connection};

pub(super) fn choices(
    db: &Connection,
    ws: &str,
    agent: &str,
    server: Option<&str>,
) -> Result<Vec<RequestedTool>> {
    let servers = match server {
        Some(id) => vec![get(db, ws, id)?],
        None => list(db, ws)?,
    };
    let mut out = vec![];
    for s in servers.iter().filter(|s| s.available()) {
        for t in &s.tools {
            if let Some(access_id) = t.access_id.as_ref().filter(|id| !id.is_empty()) {
                out.push(RequestedTool {
                    agent_id: agent.to_owned(),
                    server_id: s.id.clone(),
                    tool: t.tool.clone(),
                    access_id: access_id.clone(),
                    effect: t.effect,
                });
            }
        }
    }
    Ok(out)
}

pub(super) fn matches(pin: &RequestedTool, s: &McpServer, t: &McpTool) -> bool {
    s.available()
        && s.id == pin.server_id
        && pin.tool == t.tool
        && pin.effect == t.effect
        && t.access_id.as_ref() == Some(&pin.access_id)
}

pub(super) fn check_grant(
    db: &Connection,
    ws: &str,
    pin: &RequestedTool,
    updated_at: chausar_kernel::Ms,
    definition: &str,
) -> Result<()> {
    let s = get(db, ws, &pin.server_id).map_err(|_| changed())?;
    if s.updated_at != updated_at
        || s.reconnect_epoch.is_some()
        || pin.access_id.is_empty()
        || definition.is_empty()
        || !s.tools.iter().any(|t| t.classified && t.definition == definition && matches(pin, &s, t))
    {
        return Err(changed());
    }
    Ok(())
}

pub(crate) fn selected(ctx: &Ctx) -> Result<Option<RequestedTool>> {
    if !matches!(ctx.actor, Actor::Agent { .. }) {
        return Ok(None);
    }
    let Some(run_tool) = ctx.k.ext::<RunTool>() else { return Ok(None) };
    ctx.read(|db| (run_tool.0)(db, ctx.workspace()?, &ctx.actor))
}

/// Check first, even before attempting to start a program or refresh its
/// catalogue. An older provider session can still remember other tool names.
pub(crate) fn verify(ctx: &Ctx, name: &str) -> Result<()> {
    if let Some(pin) = selected(ctx)? {
        if pin.tool != name {
            return Err(changed());
        }
        let s = ctx.read(|db| get(db, ctx.workspace()?, &pin.server_id)).map_err(|_| changed())?;
        if !s.tools.iter().any(|t| matches(&pin, &s, t)) {
            return Err(changed());
        }
    }
    Ok(())
}

/// Accounts on a transferred engine and secrets left behind by a restore
/// need a fresh decision. Preserve the catalogue (including old visibility
/// flags), classifications and missing IDs pending a new sign-in. Calling
/// this only at wake keeps identities stable across normal restarts.
pub(crate) fn renew_after_move(tx: &chausar_kernel::Tx, ws: &str) -> Result<()> {
    use chausar_kernel::hold::{self, Why};
    use chausar_kernel::rusqlite::{self, params};
    use serde_json::Value;
    if !matches!(hold::get(tx, ws)?.map(|h| h.why), Some(Why::Arrived | Why::PutBack)) {
        return Ok(());
    }
    let mut read = tx.prepare(
        "SELECT id, tools FROM mcp_servers WHERE workspace_id=? AND state<>'removed' AND tools<>'[]'",
    )?;
    let rows = read
        .query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, raw) in rows {
        let mut tools: Vec<Value> = serde_json::from_str(&raw)?;
        for tool in &mut tools {
            if tool["access_id"].is_string() {
                tool["access_id"] = Value::String(chausar_kernel::new_id("access"));
            }
        }
        tx.execute(
            "UPDATE mcp_servers SET tools=? WHERE id=? AND workspace_id=?",
            params![serde_json::to_string(&tools)?, id, ws],
        )?;
    }
    Ok(())
}
