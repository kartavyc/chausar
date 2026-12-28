//! Browser profiles the owner manages: who may use which, a new name, and forgetting one with its
//! sign-ins. A profile is a Chrome folder of its own; what it keeps (cookies, sessions) is what an
//! agent borrows when it uses it, so the owner says which agents may.

use crate::hub::Hub;
use crate::model::{ProfileKind, Tab, TabEvent};
use chausar_kernel::kernel::{BrowserProfileGrant, CopyBrowserProfile, InvalidateBrowserRefs};
use chausar_kernel::{Actor, Code, Ctx, DONE, Effect, Error, Facts, NewEvent, Op, Result, Setup, Tx};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentsIn {
    /// A named profile.
    pub id: String,
    /// The agents that may use it. An empty list means none.
    pub agents: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ForgetIn {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Forgotten {
    pub id: String,
    /// Tabs that were open in it and are now closed.
    pub tabs_closed: u32,
}

/// The agents the owner let use this profile.
pub fn agents_of(c: &Ctx, profile: &str) -> Result<Vec<String>> {
    c.read(|db| profile_agents(db, profile))
}

fn profile_agents(db: &rusqlite::Connection, profile: &str) -> Result<Vec<String>> {
    let mut q = db.prepare(
        "SELECT agent_id FROM browser_profile_agents WHERE profile_id=? ORDER BY created_at, agent_id",
    )?;
    Ok(q.query_map([profile], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Whether the caller may use a profile. The owner and Chausar's own steps may use any. An agent may
/// use the shared one, its own, and the named ones it was let into. A workflow runs with nobody's
/// sign-ins but the shared ones: a named profile is for people and the agents the owner chose.
fn permits(actor: &Actor, kind: ProfileKind, of_agent: Option<&str>, granted: bool) -> bool {
    match actor {
        Actor::Agent { agent_id, .. } => match kind {
            ProfileKind::Shared => true,
            ProfileKind::Agent => of_agent == Some(agent_id.as_str()),
            ProfileKind::Named => granted,
            ProfileKind::System => false,
        },
        Actor::Workflow { .. } => matches!(kind, ProfileKind::Shared),
        Actor::Person { .. } => false,
        Actor::Owner | Actor::System { .. } => true,
    }
}

pub fn may_use(c: &Ctx, id: &str, kind: ProfileKind, of_agent: Option<&str>) -> Result<()> {
    let granted = kind == ProfileKind::Named && let_agent_in(c, id)?;
    if permits(&c.actor, kind, of_agent, granted) {
        return Ok(());
    }
    Err(denied())
}

fn let_agent_in(c: &Ctx, id: &str) -> Result<bool> {
    let Some(agent) = c.actor.agent_id() else { return Ok(false) };
    Ok(agents_of(c, id)?.iter().any(|a| a == agent))
}

pub(crate) fn denied() -> Error {
    Error::new(Code::Denied, "You are not allowed to use that browser profile.")
        .recovery("Ask the owner to let you use it, or use the shared browser.")
}

/// IDs for the current caller, as a single SQL parameter for list queries. Apply the same rules
/// as opening a tab, before sorting and limiting results. None means unrestricted owner access.
pub(crate) fn visible(c: &Ctx, db: &rusqlite::Connection) -> Result<Option<Vec<String>>> {
    if matches!(c.actor, Actor::Owner | Actor::System { .. }) {
        return Ok(None);
    }
    let mut q = db.prepare_cached(
        "SELECT p.id, p.kind, p.agent_id, a.agent_id IS NOT NULL
         FROM browser_profiles p LEFT JOIN browser_profile_agents a
         ON a.profile_id=p.id AND a.workspace_id=p.workspace_id AND a.agent_id=?2
         WHERE p.workspace_id=?1",
    )?;
    let mut rows = q.query(params![c.workspace()?, c.actor.agent_id()])?;
    let mut ids = vec![];
    while let Some(row) = rows.next()? {
        let kind = chausar_kernel::enum_col(row, "kind")?;
        let of_agent: Option<String> = row.get(2)?;
        if permits(&c.actor, kind, of_agent.as_deref(), row.get(3)?) {
            ids.push(row.get(0)?);
        }
    }
    Ok(Some(ids))
}

pub(crate) fn visible_json(c: &Ctx, db: &rusqlite::Connection) -> Result<Option<String>> {
    Ok(visible(c, db)?.as_ref().map(serde_json::to_string).transpose()?)
}

/// The same check for a tab that is already open: knowing its id must not be enough.
pub fn may_drive(c: &Ctx, tab: &Tab) -> Result<()> {
    if matches!(c.actor, Actor::Owner | Actor::System { .. }) {
        return Ok(());
    }
    c.read(|db| may_drive_in(c, db, tab))
}

pub(crate) fn may_drive_in(c: &Ctx, db: &rusqlite::Connection, tab: &Tab) -> Result<()> {
    if matches!(c.actor, Actor::Owner | Actor::System { .. })
        || (may_use_in(db, c.workspace()?, &c.actor, &tab.profile_id)?
            && crate::chat::permits(c, db, &tab.id)?)
    {
        return Ok(());
    }
    Err(denied())
}

pub(crate) fn may_use_in(db: &rusqlite::Connection, ws: &str, actor: &Actor, profile: &str) -> Result<bool> {
    let row = db
        .query_row(
            "SELECT p.kind, p.agent_id, EXISTS(
            SELECT 1 FROM browser_profile_agents a WHERE a.profile_id=p.id
              AND a.workspace_id=p.workspace_id AND a.agent_id=?3
         ) FROM browser_profiles p WHERE p.id=?1 AND p.workspace_id=?2",
            params![profile, ws, actor.agent_id()],
            |r| {
                Ok((
                    chausar_kernel::enum_col(r, "kind")?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            },
        )
        .optional()?;
    Ok(row.is_some_and(|(kind, of_agent, granted)| permits(actor, kind, of_agent.as_deref(), granted)))
}

pub(crate) fn require_managed(db: &rusqlite::Connection, ws: &str, profile: &str) -> Result<()> {
    let found: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM browser_profiles WHERE id=? AND workspace_id=? AND kind!='system')",
        params![profile, ws],
        |r| r.get(0),
    )?;
    if !found {
        return Err(Error::not_found("browser profile", profile));
    }
    Ok(())
}

pub(crate) fn close_profile_tabs(tx: &Tx, ws: &str, profile: &str) -> Result<u32> {
    // The caller has stopped Chrome under the admission lock. Select and close in the
    // same transaction so a concurrent explicit close also cannot leave a stale snapshot.
    let mut q =
        tx.prepare("SELECT id FROM browser_tabs WHERE workspace_id=? AND profile_id=? AND state!='closed'")?;
    let open: Vec<String> =
        q.query_map(params![ws, profile], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for tab in &open {
        tx.advance::<crate::model::HandoffMachine>(tab, TabEvent::Close, None)?;
    }
    Ok(open.len() as u32)
}

fn save_agents(tx: &Tx, ws: &str, id: &str, mut agents: Vec<String>) -> Result<bool> {
    agents.sort();
    agents.dedup();
    if agents.len() > 200 || agents.iter().any(|a| a.trim().is_empty() || a.len() > 100) {
        return Err(Error::invalid("That list of agents is not valid."));
    }
    let revoked = profile_agents(tx, id)?.iter().any(|a| agents.binary_search(a).is_err());
    tx.execute("DELETE FROM browser_profile_agents WHERE profile_id=?", [id])?;
    for a in &agents {
        tx.execute(
            "INSERT INTO browser_profile_agents(profile_id,workspace_id,agent_id,created_at) VALUES(?,?,?,?)",
            params![id, ws, a, tx.now],
        )?;
    }
    if revoked {
        tx.execute(
            "DELETE FROM browser_tab_shares WHERE workspace_id=?1
             AND tab_id IN (SELECT id FROM browser_tabs WHERE workspace_id=?1 AND profile_id=?2)
             AND agent_id NOT IN (SELECT agent_id FROM browser_profile_agents WHERE profile_id=?2)",
            params![ws, id],
        )?;
    }
    tx.emit(NewEvent::new(ws, "browser_profiles", "updated", id, json!({"agents": agents})))?;
    Ok(revoked)
}

// The new agent has no browser grants. Add just the one the owner selected, using the
// current list so another owner's changes cannot be undone by an old copy dialog.
fn grant_copy(
    c: &Ctx,
    tx: &Tx,
    source: &str,
    target: &str,
    profile: &BrowserProfileGrant,
) -> Result<InvalidateBrowserRefs> {
    let ws = c.workspace()?;
    let id = &profile.id;
    if ["browser.open", "browser.profile_agents", "browser.profile_default_set"]
        .iter()
        .any(|op| c.k.ops().get(op).is_none())
    {
        return Err(Error::conflict("This agent’s browser profile is unavailable."));
    }
    crate::defaults::recheck(tx, ws, source, id)?;
    let named: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM browser_profiles
         WHERE workspace_id=? AND id=? AND kind='named' AND name=?)",
        params![ws, id, profile.name],
        |r| r.get(0),
    )?;
    if !named || profile.name.trim().is_empty() || matches!(id.as_str(), "own" | "shared") {
        return Err(Error::conflict("This agent’s browser profile is unavailable."));
    }
    let mut agents = profile_agents(tx, id)?;
    agents.push(target.to_owned());
    save_agents(tx, ws, id, agents)?;
    crate::defaults::save(tx, ws, target, id, "shared")?;
    let hub = Hub::of(&c.k)?;
    let id = id.clone();
    Ok(Box::new(move || hub.invalidate_profile_refs(&id, true)))
}

pub fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(CopyBrowserProfile(grant_copy)));
    let o = &mut s.ops;
    o.add(
        Op::new(Effect::Admin, "browser.profile_agents", "Choose which agents may use a browser profile")
            .ui_only()
            .describe("Agents that may use a named profile, and so its sign-ins. Others are refused.")
            .facts(|v| Facts {
                summary: Some(format!(
                    "Let {} agents use a browser profile and its sign-ins",
                    v.get("agents").and_then(Value::as_array).map_or(0, Vec::len)
                )),
                ..Default::default()
            }),
        |c: Ctx, i: AgentsIn| async move {
            let ws = c.workspace()?.to_string();
            let kind: Option<ProfileKind> = c.read(|db| {
                Ok(db
                    .query_row(
                        "SELECT kind FROM browser_profiles WHERE id=? AND workspace_id=?",
                        params![i.id, ws],
                        |r| chausar_kernel::enum_col(r, "kind"),
                    )
                    .optional()?)
            })?;
            match kind {
                None => return Err(Error::not_found("browser profile", &i.id)),
                Some(ProfileKind::Named) => {}
                Some(_) => {
                    return Err(Error::invalid(
                        "Only a profile you made can be limited to chosen agents. The shared one is open to all, and each agent's own is its alone.",
                    ));
                }
            }
            let hub = Hub::of(&c.k)?;
            let revoked = c.write(|tx| save_agents(tx, &ws, &i.id, i.agents))?;
            hub.invalidate_profile_refs(&i.id, !revoked);
            Ok(DONE)
        },
    );

    o.add(
        Op::new(Effect::Delete, "browser.profile_forget", "Forget a browser profile and its sign-ins")
            .ui_only()
            .describe("Close its tabs and delete the browser folder it keeps: its cookies and saved pages. Delete its saved sign-ins on this computer. This cannot be undone. Notes, downloads in your files and recorded steps are kept.")
            .facts(|v| Facts {
                summary: Some(format!(
                    "Forget browser profile {} and everything it is signed in to",
                    v.get("id").and_then(Value::as_str).unwrap_or("")
                )),
                ..Default::default()
            }),
        |c: Ctx, i: ForgetIn| async move {
            crate::saved_signins::require_profile_reset_owner(&c)?;
            let ws = c.workspace()?.to_string();
            c.read(|db| require_managed(db, &ws, &i.id))?;
            let h = Hub::of(&c.k)?;
            let session = h.profile_session(&i.id).await;
            c.read(|db| require_managed(db, &ws, &i.id))?;
            c.before_acting()?;
            session.remove_data(&c.k).await?;
            crate::saved_signins::reset_profile(&c, &ws, &i.id, |tx| {
                let tabs_closed = close_profile_tabs(tx, &ws, &i.id)?;
                for table in ["browser_profile_agents", "browser_site_permissions", "browser_sites"] {
                    tx.execute(&format!("DELETE FROM {table} WHERE workspace_id=? AND profile_id=?"), params![ws, i.id])?;
                }
                tx.execute("DELETE FROM browser_profiles WHERE id=? AND workspace_id=?", params![i.id, ws])?;
                tx.emit(NewEvent::new(&ws, "browser_profiles", "forgotten", &i.id, json!({})))?;
                Ok(Forgotten { id: i.id.clone(), tabs_closed })
            })
        },
    );
}
