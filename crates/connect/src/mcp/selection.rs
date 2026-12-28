//! The owner's list of which tools of a server this workspace may use.
//!
//! Everything reads a server through `load_row`, which keeps tools that are not on the list out of
//! `McpServer.tools`: discovery, an agent's choices, permissions and calls see the same answer. The
//! list is kept apart from what the server last said it offers. A server that answers with half its
//! tools, or none, never shortens the list, and a tool that turns up later is not on it.
use super::*;
use chausar_kernel::{Actor, Tx};
use std::collections::BTreeSet;

/// One tool as the owner saw it when they chose it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpChosenTool {
    /// The server's own name for it, the same in every account.
    pub name: String,
    /// `McpTool.definition` at that time.
    pub definition: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct McpSelection {
    /// New with every change, so a window showing an older list cannot save over a newer one.
    pub version: String,
    /// Also holds chosen tools the server did not list at the last check.
    pub tools: Vec<McpChosenTool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpSelectTools {
    id: String,
    /// The whole list. Anything that is not on it is blocked, also what the server adds later.
    tools: Vec<McpChosenTool>,
    /// `selection.version` that was on the screen. Leave out when there was no list.
    #[serde(default)]
    seen: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpOfferAll {
    id: String,
    /// `selection.version` that was on the screen.
    seen: String,
}

impl McpSelection {
    pub(super) fn has(&self, name: &str, definition: &str) -> bool {
        self.tools.iter().any(|t| t.name == name && t.definition == definition)
    }
}

impl McpServer {
    pub(super) fn chosen(&self, t: &McpTool) -> bool {
        self.offered.as_ref().is_none_or(|o| o.tool(t).is_some())
            && self.selection.as_ref().is_none_or(|chosen| chosen.has(&t.name, &t.definition))
    }
    /// `tool` is the full name, `mcp.<server>.<tool>`.
    pub(super) fn ensure_chosen(&self, tool: &str) -> Result<()> {
        if tool
            .strip_prefix("mcp.")
            .and_then(|name| name.split_once('.'))
            .is_some_and(|(server, _)| server == self.name)
        {
            self.ensure_policy()?;
        }
        if let Some(t) = self.not_offered.iter().find(|t| t.tool == tool) {
            self.ensure_offered()?;
            if self.offered.as_ref().is_some_and(|o| o.team_limited) {
                return Err(Error::new(Code::Denied, "This tool is outside the team's shared tools.")
                    .recovery("The owner can review the offer and the team's choices in Connections."));
            }
            return Err(Error::new(
                Code::Denied,
                format!("{} is not part of what the owner offered from {}.", t.name, self.title),
            )
            .recovery("The owner can make a new offer that includes it, in Connections."));
        }
        match self.withheld.iter().find(|t| t.tool == tool) {
            Some(t) => Err(Error::new(
                Code::Denied,
                format!("The owner has not chosen {} from {} for this workspace.", t.name, self.title),
            )
            .recovery("The owner can choose it under this server in Connections.")),
            None => Ok(()),
        }
    }
}

/// Servers may send the same schema with its fields in another order.
fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let fields: BTreeMap<_, _> = m.iter().collect();
            Value::Object(fields.into_iter().map(|(k, v)| (k.clone(), sorted(v))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// Covers what `McpTool::same_definition` compares, except the name of the account it is in.
pub(super) fn definition(t: &McpTool) -> String {
    crate::content_hash(&json!([t.name, t.description, t.hint, sorted(&t.input_schema)]))
}

/// A list that cannot be read blocks every tool until the owner makes a new one.
pub(super) fn read(r: &rusqlite::Row) -> rusqlite::Result<Option<McpSelection>> {
    let raw: Option<String> = r.get("selection")?;
    Ok(raw.map(|raw| serde_json::from_str(&raw).unwrap_or_default()))
}

/// Another account of the same server starts with the same list.
pub(super) fn inherit(tx: &Tx, from: &str, to: &str) -> Result<()> {
    tx.execute(
        "UPDATE mcp_servers SET selection=(SELECT selection FROM mcp_servers WHERE id=?) WHERE id=?",
        params![from, to],
    )?;
    Ok(())
}

/// Say why a blocked tool cannot be used, before a server is started or a person is asked.
pub(crate) fn verify(ctx: &Ctx, name: &str) -> Result<()> {
    let Ok(ws) = ctx.workspace() else { return Ok(()) };
    ctx.read(|db| list(db, ws))?.iter().try_for_each(|s| s.ensure_chosen(name))
}

fn owner(ctx: &Ctx) -> Result<&str> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can choose which tools a server offers."));
    }
    ctx.workspace()
}

fn check_seen(s: &McpServer, seen: Option<&str>) -> Result<()> {
    if s.selection.as_ref().map(|chosen| chosen.version.as_str()) == seen {
        return Ok(());
    }
    Err(Error::conflict("The list of chosen tools changed in another window.")
        .recovery("Look at the list again before saving."))
}

/// Save for the original server and every account of it, in one step.
fn store(tx: &Tx, s: &McpServer, chosen: Option<&McpSelection>) -> Result<McpServer> {
    let root = s.account_of.as_deref().unwrap_or(&s.id);
    let raw = chosen.map(serde_json::to_string).transpose()?;
    for one in list(tx, &s.workspace_id)? {
        if one.id != root && one.account_of.as_deref() != Some(root) {
            continue;
        }
        one.ensure_policy()?;
        tx.execute(
            "UPDATE mcp_servers SET selection=?, updated_at=? WHERE id=?",
            params![raw, tx.now, one.id],
        )?;
        tx.emit(NewEvent::new(
            &s.workspace_id,
            "mcp_servers",
            "updated",
            &one.id,
            json!({ "tools_changed": true }),
        ))?;
    }
    get(tx, &s.workspace_id, &s.id)
}

fn select(ctx: &Ctx, i: McpSelectTools) -> Result<McpServer> {
    let ws = owner(ctx)?;
    ctx.write(|tx| {
        let s = get(tx, ws, &i.id)?;
        check_seen(&s, i.seen.as_deref())?;
        // Only what the owner could see: listed now as it is, or already on the list.
        let known = |c: &McpChosenTool| {
            s.tools.iter().chain(&s.withheld).any(|t| t.name == c.name && t.definition == c.definition)
                || s.selection.as_ref().is_some_and(|old| old.has(&c.name, &c.definition))
        };
        if !i.tools.iter().all(known) {
            return Err(Error::conflict("This server's tools changed since you looked.")
                .recovery("Look at the list again before saving."));
        }
        let tools: BTreeSet<McpChosenTool> = i.tools.iter().cloned().collect();
        let chosen = McpSelection { version: new_id("sel"), tools: tools.into_iter().collect() };
        store(tx, &s, Some(&chosen))
    })
}

fn offer_all(ctx: &Ctx, i: McpOfferAll) -> Result<McpServer> {
    let ws = owner(ctx)?;
    ctx.write(|tx| {
        let s = get(tx, ws, &i.id)?;
        check_seen(&s, Some(&i.seen))?;
        store(tx, &s, None)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "mcp.select_tools", "Choose which tools an MCP server offers")
            .describe("Offer only the listed tools of a server and its accounts. Every other tool is blocked, also ones the server adds later.")
            .ui_only(),
        |c: Ctx, i: McpSelectTools| async move {
            let h = hub(&c)?;
            let mut pool = h.mcp.running.lock().await;
            let server = select(&c, i)?;
            // All named accounts inherit the same restriction. Retire any
            // transport that may hold state from a previously allowed call.
            pool.retain(|key, live| !key.in_family(&server) || !live.client.service().used());
            Ok::<_, Error>(server)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "mcp.offer_all_tools", "Offer every tool an MCP server lists")
            .describe(
                "Remove the owner's list for a server and its accounts. Tools it adds later are offered too.",
            )
            .ui_only(),
        |c: Ctx, i: McpOfferAll| async move { offer_all(&c, i) },
    );
}
