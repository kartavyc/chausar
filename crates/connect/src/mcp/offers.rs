//! One tool server setup, offered by the owner to workspaces they choose.
//!
//! An offer is a record of its own: a program or address, the names of the secrets it needs (never a
//! value) and a fixed list of tools. A workspace that is offered it has nothing yet. The owner sets
//! it up there, with that workspace's own keys and sign-in, and gets an ordinary server of that
//! workspace which can never do more than the offer.
//!
//! The limit is not copied to the server. Every read of a server looks up the offer it came from
//! (`SERVERS`), so taking an offer back holds from that moment, for discovery and for calls. Being
//! offered it again makes a new grant, and the server stays off until the owner switches it on in
//! that workspace (`renew`). A saved team can further restrict this fixed list across its workspaces.
use super::*;
use chausar_kernel::Tx;

/// Reads servers together with what the offer behind each allows now: `offer_tools` is NULL when it
/// came from no offer, or from one that this workspace does not have (any more).
pub(super) const SERVERS: &str = "SELECT s.*, (SELECT o.tools FROM mcp_offer_workspaces g
   JOIN mcp_offers o ON o.id=g.offer_id
   WHERE g.id=s.offer_grant AND g.offer_id=s.offer_id AND g.workspace_id=s.workspace_id) AS offer_tools,
 EXISTS(SELECT 1 FROM mcp_offer_workspaces g JOIN mcp_offers o ON o.id=g.offer_id
   WHERE g.offer_id=s.offer_id AND g.workspace_id=s.workspace_id) AS offer_assigned
 FROM mcp_servers s";

/// `McpServer.origin` of a server set up from an offer.
pub(super) const ORIGIN: &str = "offer";

/// A tool in an offer, as the owner saw it when they made the offer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct McpOfferTool {
    pub name: String,
    /// The server's own words: outside text.
    #[serde(default)]
    pub description: String,
    /// `McpTool.definition`: the same name with another definition is not this tool.
    pub definition: String,
    /// Set when the owner said it does something more serious than sending. A workspace starts with
    /// it. Anything milder is not handed on and counts as sending until chosen there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
}

/// On a server set up from an offer.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct McpOffered {
    /// False after the owner took the offer back, or on an engine that never made it: nothing starts
    /// this server and none of its tools can be used.
    pub current: bool,
    /// The owner can switch it on again here after making the offer again.
    pub assigned: bool,
    #[serde(skip)]
    pub(super) offer_id: String,
    #[serde(skip)]
    tools: Vec<McpOfferTool>,
    #[serde(skip)]
    pub(super) team_limited: bool,
}

impl McpOffered {
    pub(super) fn tool(&self, t: &McpTool) -> Option<&McpOfferTool> {
        self.tools.iter().find(|o| o.name == t.name && o.definition == t.definition)
    }
}

/// An offer that cannot be read allows nothing.
pub(super) fn read(db: &rusqlite::Connection, r: &rusqlite::Row) -> rusqlite::Result<Option<McpOffered>> {
    let Some(offer_id) = r.get::<_, Option<String>>("offer_id")? else { return Ok(None) };
    let raw: Option<String> = r.get("offer_tools")?;
    let mut stored = raw.as_deref().and_then(team_tools::OfferTools::read);
    let team_limited = match &mut stored {
        Some(list) => list.restrict(db, &r.get::<_, String>("workspace_id")?)?,
        None => false,
    };
    Ok(Some(McpOffered {
        offer_id,
        current: stored.is_some(),
        team_limited,
        assigned: r.get("offer_assigned")?,
        tools: stored.map(|s| s.tools).unwrap_or_default(),
    }))
}

impl McpServer {
    pub(super) fn ensure_library(&self) -> Result<()> {
        if self.offered.is_some() {
            return Err(Error::new(Code::Denied, "This offer covers only the tools listed in it."));
        }
        Ok(())
    }

    pub(super) fn ensure_offered(&self) -> Result<()> {
        if self.offered.as_ref().is_none_or(|o| o.current) {
            return Ok(());
        }
        Err(Error::new(Code::Denied, format!("{} is no longer offered to this workspace.", self.title))
            .recovery("The owner can offer it to this workspace again, or remove it in Connections."))
    }
}

/// The effect to hand on with a tool. Milder than sending is the other workspace's own decision.
pub(super) fn strict(t: &McpTool) -> Option<Effect> {
    let serious = matches!(t.effect, Effect::Delete | Effect::Publish | Effect::Spend | Effect::Admin);
    (t.classified && serious).then_some(t.effect)
}

/// The grant `ws` has for this offer now.
fn grant(c: &rusqlite::Connection, offer: &str, ws: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "SELECT id FROM mcp_offer_workspaces WHERE offer_id=? AND workspace_id=?",
        params![offer, ws],
        |r| r.get(0),
    )
    .optional()?)
}

/// Tie a new server to the grant it is set up under, which must still stand.
pub(super) fn bind(tx: &Tx, ws: &str, server: &str, offer: &str, seen: &str) -> Result<()> {
    if grant(tx, offer, ws)?.as_deref() != Some(seen) {
        return Err(Error::conflict("This tool server is no longer offered to this workspace."));
    }
    if list(tx, ws)?.iter().any(|s| {
        s.id != server && s.account_of.is_none() && s.offered.as_ref().is_some_and(|o| o.offer_id == offer)
    }) {
        return Err(Error::conflict("This workspace already has this tool server."));
    }
    tx.execute("UPDATE mcp_servers SET offer_id=?, offer_grant=? WHERE id=?", params![offer, seen, server])?;
    Ok(())
}

/// Another account of a server from an offer stands and falls with the same grant.
pub(super) fn inherit(tx: &Tx, from: &McpServer, to: &str) -> Result<()> {
    from.ensure_offered()?;
    tx.execute(
        "UPDATE mcp_servers SET (offer_id,offer_grant)=(SELECT offer_id,offer_grant FROM mcp_servers WHERE id=?) WHERE id=?",
        params![from.id, to],
    )?;
    Ok(())
}

/// The owner switches a server on in its workspace. This is the only way a server that was cut off
/// comes back after being offered again.
pub(super) fn renew(ctx: &Ctx, tx: &Tx, s: &McpServer) -> Result<()> {
    let Some(o) = s.offered.as_ref().filter(|o| !o.current) else { return Ok(()) };
    match grant(tx, &o.offer_id, &s.workspace_id)? {
        Some(now) if matches!(ctx.actor, chausar_kernel::Actor::Owner) => {
            tx.execute("UPDATE mcp_servers SET offer_grant=? WHERE id=?", params![now, s.id])?;
            get(tx, &s.workspace_id, &s.id)?.ensure_offered()
        }
        _ => s.ensure_offered(),
    }
}

/// Take an offer back from one workspace: every server set up from it there goes off in the same
/// step. Its keys and sign-in stay that workspace's own until the server is removed. Returns the
/// servers to stop.
pub(super) fn withdraw(tx: &Tx, offer: &str, ws: &str) -> Result<Vec<String>> {
    let gone = tx.execute(
        "DELETE FROM mcp_offer_workspaces WHERE offer_id=? AND workspace_id=?",
        params![offer, ws],
    )?;
    if gone == 0 {
        return Ok(vec![]);
    }
    let mut stop = vec![];
    for s in list(tx, ws)? {
        if s.offered.as_ref().is_none_or(|o| o.offer_id != offer) {
            continue;
        }
        tx.execute("UPDATE mcp_servers SET enabled=0, updated_at=? WHERE id=?", params![tx.now, s.id])?;
        let news = json!({ "enabled": false, "tools_changed": true });
        tx.emit(NewEvent::new(ws, "mcp_servers", "updated", &s.id, news))?;
        stop.push(s.id);
    }
    Ok(stop)
}

/// Servers of a workspace whose offer it does not have (any more).
pub(crate) fn cut_off(c: &rusqlite::Connection, ws: &str) -> Result<Vec<String>> {
    let all = list(c, ws)?;
    Ok(all.into_iter().filter(|s| s.ensure_offered().is_err()).map(|s| s.id).collect())
}

/// Offer it to one more workspace. Nothing is set up or started there.
pub(super) fn give(tx: &Tx, offer: &str, ws: &str) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO mcp_offer_workspaces(id,offer_id,workspace_id,created_at) VALUES(?,?,?,?)",
        params![new_id("grant"), offer, ws, tx.now],
    )?;
    Ok(())
}

/// Offers belong to no workspace, so only the owner hears of them.
pub(super) fn told(tx: &Tx, kind: &str, offer: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "mcp_offers".into(),
        kind: kind.into(),
        entity_id: offer.into(),
        data: json!({}),
    })?;
    Ok(())
}

/// Workspace creation and its future offers are one transaction. Transfer uses its own import path.
pub(crate) fn new_workspace(tx: &Tx, ws: &str) -> Result<()> {
    let ids: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM mcp_offers WHERE future=1")?;
        q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in ids {
        give(tx, &id, ws)?;
        tx.execute(
            "UPDATE mcp_offers SET version=?, updated_at=? WHERE id=?",
            params![new_id("ov"), tx.now, id],
        )?;
        told(tx, "updated", &id)?;
    }
    Ok(())
}
