//! An offer is the stable identity shared by installations. Its original list
//! stays the ceiling, even after the owner clears the team's selection.
#[cfg(test)]
mod tests;

use super::offers::McpOfferTool;
use super::selection::McpChosenTool;
use super::*;
use chausar_kernel::base::ManagedWorkspaces;
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Empty, Tx};
use std::collections::BTreeSet;

/// Kept on the engine with the offer, never copied to a workspace or a grant.
/// Unrestricted offers retain the original array format. Older builds cannot
/// parse a restricted offer as an array, so will switch it off on downgrade.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OfferTools {
    pub(super) tools: Vec<McpOfferTool>,
    teams: BTreeMap<String, Vec<McpChosenTool>>,
}

impl OfferTools {
    pub(super) fn read(raw: &str) -> Option<Self> {
        if raw.trim_start().starts_with('[') {
            return Some(Self { tools: serde_json::from_str(raw).ok()?, teams: BTreeMap::new() });
        }
        let stored: Self = serde_json::from_str(raw).ok()?;
        (!stored.teams.is_empty()).then_some(stored)
    }

    fn encode(&self) -> Result<String> {
        Ok(if self.teams.is_empty() {
            serde_json::to_string(&self.tools)?
        } else {
            serde_json::to_string(self)?
        })
    }

    /// This also runs for held workspaces and queued calls without an actor.
    /// Read the destination's saved team in the same snapshot as the grant.
    pub(super) fn restrict(&mut self, db: &Connection, ws: &str) -> rusqlite::Result<bool> {
        if !self.teams.is_empty()
            && let Some(team) = team_id(db, ws)?
            && let Some(selected) = self.teams.get(&team)
        {
            self.tools.retain(|t| selected.iter().any(|s| s.name == t.name && s.definition == t.definition));
            return Ok(true);
        }
        Ok(false)
    }
}

fn team_id(db: &Connection, ws: &str) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT id FROM device_teams WHERE ?1 IN (shared_id,first_id,second_id)", [ws], |r| r.get(0))
        .optional()
}

#[derive(Serialize, JsonSchema)]
struct McpTeamToolPolicy {
    team_id: String,
    /// The offer ID, never an installation ID or a server name.
    id: String,
    title: String,
    version: String,
    tools: Vec<McpOfferTool>,
    /// Null uses the fixed offer. An empty list blocks every tool.
    selected: Option<Vec<McpChosenTool>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum TeamTools {
    Selected(Vec<McpChosenTool>),
    All(()),
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpSetTeamTools {
    team_id: String,
    id: String,
    seen: String,
    /// Require explicit null to clear a selection. Omission must never clear it.
    tools: TeamTools,
}

fn policies(ctx: &Ctx, db: &Connection) -> Result<Vec<McpTeamToolPolicy>> {
    let denied = || Error::new(Code::Denied, "Only the owner can manage team integration settings.");
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(denied());
    }
    if ctx.is_paired() {
        let device = ctx.protected_device().ok_or_else(denied)?;
        let owners = ctx.k.ext::<OwnerDevices>().ok_or_else(denied)?;
        if (owners.0)(db, device)?.is_none() {
            return Err(denied());
        }
    }
    let ws = ctx.workspace()?;
    let Some(scope) = ctx.k.ext::<ManagedWorkspaces>() else { return Ok(vec![]) };
    let rooms: Vec<_> = (scope.0)(db, ws)?.into_iter().map(|w| w.id).collect();
    if !rooms.iter().any(|id| id == ws) {
        return Ok(vec![]);
    }
    let team = team_id(db, ws)?.ok_or_else(denied)?;
    let mut q = db.prepare(
        "SELECT id,title,version,tools FROM mcp_offers WHERE id IN (
           SELECT offer_id FROM mcp_offer_workspaces WHERE workspace_id IN (SELECT value FROM json_each(?))
         ) ORDER BY title,id",
    )?;
    let mut rows = q.query([serde_json::to_string(&rooms)?])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        // A damaged offer is unavailable. Never replace its limits with defaults.
        let Some(mut stored) = OfferTools::read(&row.get::<_, String>("tools")?) else { continue };
        out.push(McpTeamToolPolicy {
            team_id: team.clone(),
            id: row.get("id")?,
            title: row.get("title")?,
            version: row.get("version")?,
            tools: stored.tools,
            selected: stored.teams.remove(&team),
        });
    }
    Ok(out)
}

fn save(ctx: &Ctx, tx: &Tx, i: McpSetTeamTools) -> Result<(McpTeamToolPolicy, BTreeSet<String>)> {
    let mut policy = policies(ctx, tx)?
        .into_iter()
        .find(|p| p.team_id == i.team_id && p.id == i.id)
        .ok_or_else(|| Error::not_found("tool server offer", &i.id))?;
    if policy.version != i.seen {
        return Err(Error::conflict("The list of chosen tools changed in another window.")
            .recovery("Look at the list again before saving."));
    }
    let raw: String = tx.query_row("SELECT tools FROM mcp_offers WHERE id=?", [&i.id], |r| r.get(0))?;
    let mut stored = OfferTools::read(&raw).ok_or_else(|| Error::not_found("tool server offer", &i.id))?;
    policy.selected = match i.tools {
        TeamTools::Selected(tools) => {
            let chosen: BTreeSet<_> = tools.into_iter().collect();
            if chosen
                .iter()
                .any(|s| !stored.tools.iter().any(|t| s.name == t.name && s.definition == t.definition))
            {
                return Err(Error::conflict("This server's tools changed since you looked.")
                    .recovery("Look at the list again before saving."));
            }
            let tools: Vec<_> = chosen.into_iter().collect();
            stored.teams.insert(i.team_id.clone(), tools.clone());
            Some(tools)
        }
        TeamTools::All(()) => {
            stored.teams.remove(&i.team_id);
            None
        }
    };
    policy.version = new_id("ov");
    tx.execute(
        "UPDATE mcp_offers SET tools=?, version=?, updated_at=? WHERE id=?",
        params![stored.encode()?, policy.version, tx.now, i.id],
    )?;
    offers::told(tx, "updated", &i.id)?;

    // Only accounts under a current grant are affected. Keep local selections,
    // credentials and reconnect revisions intact even when the list is empty.
    let mut q = tx.prepare(
        "SELECT s.workspace_id,s.id FROM mcp_servers s JOIN mcp_offer_workspaces g
           ON g.id=s.offer_grant AND g.offer_id=s.offer_id AND g.workspace_id=s.workspace_id
         JOIN device_teams t ON s.workspace_id IN (t.shared_id,t.first_id,t.second_id)
         WHERE t.id=? AND s.offer_id=? AND s.state<>'removed'",
    )?;
    let mut affected = BTreeSet::new();
    let mut rows = q.query(params![i.team_id, i.id])?;
    while let Some(row) = rows.next()? {
        let ws: String = row.get(0)?;
        let server: String = row.get(1)?;
        tx.emit(NewEvent::new(&ws, "mcp_servers", "updated", &server, json!({"tools_changed":true})))?;
        affected.insert(server);
    }
    Ok((policy, affected))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("mcp.team_tool_policies", "View shared tools for this team").ui_only().owner_only(),
        |ctx: Ctx, _: Empty| async move {
            ctx.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let result = policies(&ctx, &snapshot)?;
                snapshot.commit()?;
                Ok(result)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "mcp.set_team_tools", "Choose shared tools for this team")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: McpSetTeamTools| async move {
            let h = hub(&ctx)?;
            let mut pool = h.mcp.running.lock().await;
            let (policy, affected) = ctx.write(|tx| save(&ctx, tx, i))?;
            pool.retain(|key, _| !affected.contains(&key.server));
            Ok::<_, Error>(policy)
        },
    );
}
