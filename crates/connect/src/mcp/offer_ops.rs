//! Making an offer, choosing which workspaces have it, taking it back, and setting a server up from
//! it. All of it is the owner's, on their own screen. What an offer allows is in `offers`.
use super::offers::{self, McpOfferTool};
use super::selection::McpChosenTool;
use super::*;
use chausar_kernel::{Actor, Empty, Tx};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct McpOffer {
    id: String,
    title: String,
    /// The program or address. Environment variables and headers by name, never a value.
    transport: Transport,
    tools: Vec<McpOfferTool>,
    /// Workspaces made from now on are offered it too.
    future: bool,
    /// New with every change, so an older screen cannot give back what was taken away.
    version: String,
    /// Empty when nobody has it any more. The offer stays until it is removed.
    workspaces: Vec<McpOfferPlace>,
    created_at: Ms,
    updated_at: Ms,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
struct McpOfferPlace {
    workspace_id: String,
    /// None when the workspace is not on this engine any more.
    name: Option<String>,
    /// The owner set the server up there.
    set_up: bool,
    /// It is switched on there.
    on: bool,
}

/// An offer to this workspace that is not set up here yet.
#[derive(Debug, Clone, Serialize, JsonSchema)]
struct McpOfferHere {
    id: String,
    /// Names this very offer to this workspace: one taken back and made again is another.
    grant: String,
    title: String,
    transport: Transport,
    tools: Vec<McpOfferTool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpOfferCreate {
    /// The server in this workspace whose setup is offered. Its keys and sign-in stay here.
    id: String,
    /// Exactly what is offered, from the tools this workspace may use itself.
    tools: Vec<McpChosenTool>,
    /// Workspaces that are here now.
    workspaces: Vec<String>,
    /// Also offer it to every workspace made after this.
    #[serde(default)]
    future: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpOfferAssign {
    id: String,
    /// Every workspace that has it from now on. It is taken back from any other.
    workspaces: Vec<String>,
    future: bool,
    /// `version` that was on the screen.
    seen: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpOfferSetUp {
    id: String,
    /// `grant` that was on the screen.
    grant: String,
    /// This workspace's own value for each environment variable or header the setup names. They go
    /// to the vault. Nothing is taken from another workspace.
    #[serde(default)]
    values: BTreeMap<String, String>,
}

fn owner(ctx: &Ctx) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can offer tool servers to workspaces."));
    }
    Ok(())
}

fn offer(r: &rusqlite::Row) -> rusqlite::Result<McpOffer> {
    read_offer(r, None)
}

fn read_offer(r: &rusqlite::Row, here: Option<(&rusqlite::Connection, &str)>) -> rusqlite::Result<McpOffer> {
    let mut stored = team_tools::OfferTools::read(&r.get::<_, String>("tools")?);
    if let (Some(list), Some((db, ws))) = (&mut stored, here) {
        list.restrict(db, ws)?;
    }
    Ok(McpOffer {
        id: r.get("id")?,
        title: r.get("title")?,
        transport: json_col(r, "transport")?,
        // One that cannot be read allows nothing (`offers::read`), and is shown so.
        tools: stored.map(|s| s.tools).unwrap_or_default(),
        future: r.get("future")?,
        version: r.get("version")?,
        workspaces: vec![],
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

fn places(c: &rusqlite::Connection, offer: &str) -> Result<Vec<McpOfferPlace>> {
    let mut q = c.prepare_cached(
        "SELECT g.workspace_id, w.name, count(s.id), coalesce(max(s.enabled AND s.offer_grant=g.id),0)
         FROM mcp_offer_workspaces g LEFT JOIN workspaces w ON w.id=g.workspace_id
         LEFT JOIN mcp_servers s ON s.workspace_id=g.workspace_id AND s.offer_id=g.offer_id AND s.state<>'removed'
         WHERE g.offer_id=? GROUP BY g.id ORDER BY w.created_at, g.id",
    )?;
    let rows = q.query_map([offer], |r| {
        Ok(McpOfferPlace {
            workspace_id: r.get(0)?,
            name: r.get(1)?,
            set_up: r.get::<_, i64>(2)? > 0,
            on: r.get::<_, i64>(3)? != 0,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn find(c: &rusqlite::Connection, id: &str) -> Result<McpOffer> {
    let mut o = c
        .query_row("SELECT * FROM mcp_offers WHERE id=?", [id], offer)
        .optional()?
        .ok_or_else(|| Error::not_found("tool server offer", id))?;
    o.workspaces = places(c, id)?;
    Ok(o)
}

fn all(ctx: &Ctx) -> Result<Vec<McpOffer>> {
    owner(ctx)?;
    ctx.read(|db| {
        let mut q = db.prepare("SELECT * FROM mcp_offers ORDER BY title, id")?;
        let mut all = q.query_map([], offer)?.collect::<rusqlite::Result<Vec<_>>>()?;
        for o in &mut all {
            o.workspaces = places(db, &o.id)?;
        }
        Ok(all)
    })
}

/// Only a workspace that is here and in use can be given something new.
fn give(tx: &Tx, offer: &str, ws: &str) -> Result<()> {
    let open: bool =
        tx.query_row("SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active')", [ws], |r| {
            r.get(0)
        })?;
    if !open {
        return Err(Error::conflict("One of these workspaces is archived or gone.")
            .recovery("Look at the list again before saving."));
    }
    offers::give(tx, offer, ws)
}

fn create(ctx: &Ctx, i: McpOfferCreate) -> Result<McpOffer> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        let s = get(tx, ws, &i.id)?;
        s.ensure_policy()?;
        if s.account_of.is_some() {
            return Err(Error::invalid("Choose the original tool server to make an offer."));
        }
        // Otherwise taking the first offer back would leave a second one standing.
        if s.offered.is_some() {
            return Err(Error::invalid("This tool server came from an offer itself.")
                .recovery("Choose more workspaces for that offer instead."));
        }
        // A server saved by an old build may predate the check for secrets in addresses and arguments.
        check_transport(&s.transport)?;
        if i.tools.is_empty() {
            return Err(Error::invalid("Choose at least one tool to offer."));
        }
        let chosen: BTreeSet<&McpChosenTool> = i.tools.iter().collect();
        let tools = chosen
            .iter()
            .map(|c| {
                let t = s.tools.iter().find(|t| t.name == c.name && t.definition == c.definition);
                t.map(|t| McpOfferTool {
                    name: t.name.clone(),
                    description: t.description.clone(),
                    definition: t.definition.clone(),
                    effect: offers::strict(t),
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                Error::conflict("This server's tools changed since you looked.")
                    .recovery("Look at the list again before saving.")
            })?;
        if i.workspaces.iter().any(|id| id == ws) {
            return Err(Error::invalid("Choose workspaces other than the one this server is in."));
        }
        let id = new_id("offer");
        tx.execute(
            "INSERT INTO mcp_offers(id,title,transport,tools,future,version,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?)",
            params![
                id,
                s.title,
                serde_json::to_string(&names_only(s.transport))?,
                serde_json::to_string(&tools)?,
                i.future,
                new_id("ov"),
                tx.now,
                tx.now
            ],
        )?;
        for to in &i.workspaces {
            give(tx, &id, to)?;
        }
        offers::told(tx, "created", &id)?;
        find(tx, &id)
    })
}

/// Values are stored empty already. This keeps it so whatever the row holds.
fn names_only(mut t: Transport) -> Transport {
    let (Transport::Stdio { env: values, .. } | Transport::Http { headers: values, .. }) = &mut t;
    values.values_mut().for_each(String::clear);
    t
}

/// Servers that lost their offer stop now, with any sign-in still open for them.
async fn stop(ctx: &Ctx, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let h = hub(ctx)?;
    for id in ids {
        h.mcp.cancel_sign_in(id);
        h.mcp.stop(id).await;
    }
    Ok(())
}

async fn assign(ctx: &Ctx, i: McpOfferAssign) -> Result<McpOffer> {
    owner(ctx)?;
    let (now, lost) = ctx.write(|tx| {
        let old = find(tx, &i.id)?;
        check_seen(&old, &i.seen)?;
        let mut lost = vec![];
        for p in old.workspaces.iter().filter(|p| !i.workspaces.contains(&p.workspace_id)) {
            lost.extend(offers::withdraw(tx, &i.id, &p.workspace_id)?);
        }
        for to in &i.workspaces {
            if !old.workspaces.iter().any(|p| p.workspace_id == *to) {
                give(tx, &i.id, to)?;
            }
        }
        tx.execute(
            "UPDATE mcp_offers SET future=?, version=?, updated_at=? WHERE id=?",
            params![i.future, new_id("ov"), tx.now, i.id],
        )?;
        offers::told(tx, "updated", &i.id)?;
        Ok((find(tx, &i.id)?, lost))
    })?;
    stop(ctx, &lost).await?;
    Ok(now)
}

fn check_seen(offer: &McpOffer, seen: &str) -> Result<()> {
    if offer.version == seen {
        return Ok(());
    }
    Err(Error::conflict("Who has this offer changed in another window.")
        .recovery("Look at the list again before saving."))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpOfferRemove {
    id: String,
    seen: String,
}

async fn remove(ctx: &Ctx, i: McpOfferRemove) -> Result<Done> {
    owner(ctx)?;
    let id = &i.id;
    let lost = ctx.write(|tx| {
        let old = find(tx, id)?;
        check_seen(&old, &i.seen)?;
        let mut lost = vec![];
        for p in old.workspaces {
            lost.extend(offers::withdraw(tx, id, &p.workspace_id)?);
        }
        tx.execute("DELETE FROM mcp_offers WHERE id=?", [id])?;
        offers::told(tx, "deleted", id)?;
        Ok(lost)
    })?;
    stop(ctx, &lost).await?;
    Ok(DONE)
}

fn offered(ctx: &Ctx) -> Result<Vec<McpOfferHere>> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let here = list(db, ws)?;
        let mut q = db.prepare_cached(
            "SELECT o.*, g.id AS grant_id FROM mcp_offer_workspaces g JOIN mcp_offers o ON o.id=g.offer_id
             WHERE g.workspace_id=? ORDER BY o.title, o.id",
        )?;
        let rows =
            q.query_map([ws], |r| Ok((read_offer(r, Some((db, ws)))?, r.get::<_, String>("grant_id")?)))?;
        let mut out = vec![];
        for row in rows {
            let (o, grant) = row?;
            let set_up = |s: &McpServer| {
                s.account_of.is_none() && s.offered.as_ref().is_some_and(|x| x.offer_id == o.id)
            };
            if !here.iter().any(set_up) {
                out.push(McpOfferHere {
                    id: o.id,
                    grant,
                    title: o.title,
                    transport: o.transport,
                    tools: o.tools,
                });
            }
        }
        Ok(out)
    })
}

fn set_up(ctx: &Ctx, mut i: McpOfferSetUp) -> Result<McpServer> {
    owner(ctx)?;
    let o = ctx.read(|db| find(db, &i.id))?;
    let mut transport = o.transport;
    let (Transport::Stdio { env: values, .. } | Transport::Http { headers: values, .. }) = &mut transport;
    for (name, value) in values.iter_mut() {
        *value = i
            .values
            .remove(name)
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| Error::invalid(format!("Enter this workspace's own value for {name}.")))?;
    }
    if !i.values.is_empty() {
        return Err(Error::invalid("This offer does not ask for one of these values."));
    }
    let entry = McpAdd { name: o.title, transport, origin: Some(offers::ORIGIN.into()) };
    insert_as(ctx, entry, false, Source::Offer { id: &i.id, grant: &i.grant })?
        .ok_or_else(|| Error::internal("MCP server was not added"))
}

pub(super) fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("mcp.offers", "List tool servers offered to workspaces")
            .describe("Every offer the owner made, with the workspaces that have it, also when none does.")
            .ui_only(),
        |c: Ctx, _: Empty| async move { all(&c) },
    );
    o.add(
        Op::new(Effect::Admin, "mcp.offer_create", "Offer a tool server to workspaces")
            .describe("Offer this server's setup and the listed tools to chosen workspaces, now or also later ones. No key or sign-in goes along, and nothing starts there.")
            .ui_only(),
        |c: Ctx, i: McpOfferCreate| async move { create(&c, i) },
    );
    o.add(
        Op::new(Effect::Admin, "mcp.offer_assign", "Choose which workspaces have an offer")
            .describe("Set exactly which workspaces have an offer. Servers set up from it anywhere else stop at once.")
            .ui_only(),
        |c: Ctx, i: McpOfferAssign| async move { assign(&c, i).await },
    );
    o.add(
        Op::new(Effect::Admin, "mcp.offer_remove", "Remove an offer")
            .describe("Take an offer back from every workspace and delete it.")
            .ui_only(),
        |c: Ctx, i: McpOfferRemove| async move { remove(&c, i).await },
    );
    o.add(
        Op::read("mcp.offered", "List tool servers offered to this workspace")
            .describe("Offers this workspace has and has not set up.")
            .ui_only(),
        |c: Ctx, _: Empty| async move { offered(&c) },
    );
    o.add(
        Op::new(Effect::Admin, "mcp.offer_set_up", "Set up an offered tool server here")
            .describe("Add a server to this workspace from an offer, with this workspace's own keys.")
            .ui_only(),
        |c: Ctx, i: McpOfferSetUp| async move { set_up(&c, i) },
    );
}
