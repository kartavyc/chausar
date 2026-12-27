//! Which sign-ins to use for a new tab when the agent has not specified one.
//! An unavailable default blocks opening. Never substitute a different account.
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, NewEvent, Op, Result, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct BrowserAgent {
    agent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct SetBrowserDefault {
    agent: String,
    /// shared, own, or the ID of an allowed named profile.
    choice: String,
    /// The last selection this person saw.
    expected: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct BrowserDefault {
    choice: String,
    available: bool,
}

fn read(db: &Connection, ws: &str, agent: &str) -> Result<String> {
    Ok(db
        .query_row(
            "SELECT choice FROM browser_agent_defaults WHERE workspace_id=? AND agent_id=?",
            params![ws, agent],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| "shared".into()))
}

fn allowed(db: &Connection, ws: &str, agent: &str, choice: &str) -> Result<bool> {
    if matches!(choice, "own" | "shared") {
        return Ok(true);
    }
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM browser_profiles p JOIN browser_profile_agents a
           ON p.workspace_id=a.workspace_id AND p.id=a.profile_id
         WHERE p.workspace_id=? AND p.kind='named' AND p.id=? AND a.agent_id=?)",
        params![ws, choice, agent],
        |r| r.get(0),
    )?)
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This agent’s browser profile is unavailable.")
        .recovery("Ask the owner to choose another browser profile for this agent.")
}

async fn check(c: &Ctx, agent: &str) -> Result<()> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can choose an agent’s browser profile."));
    }
    if agent.is_empty() || agent.len() > 100 {
        return Err(Error::invalid("That list of agents is not valid."));
    }
    // The standalone browser does not install the agents module.
    if c.k.ops().get("agents.get").is_some() {
        c.call("agents.get", json!({"id":agent})).await?;
    }
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("browser.profile_default", "Check an agent’s default browser profile").ui_only(),
        |c: Ctx, i: BrowserAgent| async move {
            check(&c, &i.agent).await?;
            let ws = c.workspace()?;
            c.read(|db| {
                let choice = read(db, ws, &i.agent)?;
                Ok(BrowserDefault { available: allowed(db, ws, &i.agent, &choice)?, choice })
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "browser.profile_default_set", "Choose an agent’s default browser profile")
            .ui_only(),
        |c: Ctx, i: SetBrowserDefault| async move {
            check(&c, &i.agent).await?;
            let ws = c.workspace()?;
            c.write(|tx| {
                if read(tx, ws, &i.agent)? != i.expected {
                    return Err(Error::new(
                        Code::NotAllowedNow,
                        "This browser choice changed. Reload it and choose again.",
                    ));
                }
                if !allowed(tx, ws, &i.agent, &i.choice)? {
                    return Err(unavailable());
                }
                tx.execute(
                    "INSERT INTO browser_agent_defaults(workspace_id, agent_id, choice) VALUES(?,?,?)
                     ON CONFLICT(workspace_id,agent_id) DO UPDATE SET choice=excluded.choice",
                    params![ws, i.agent, i.choice],
                )?;
                tx.emit(NewEvent::new(ws, "browser_profiles", "default_changed", &i.agent, json!({})))?;
                Ok(BrowserDefault { choice: i.choice, available: true })
            })
        },
    );
}

/// A preference is used only when the caller has not deliberately picked a profile.
pub fn resolve(c: &Ctx, ws: &str, explicit: Option<&str>, own: bool) -> Result<Option<String>> {
    let Some(agent) = c.actor.agent_id() else { return Ok(None) };
    if explicit.is_some() || own {
        return Ok(None);
    }
    c.read(|db| {
        let choice = read(db, ws, agent)?;
        if !allowed(db, ws, agent, &choice)? {
            return Err(unavailable());
        }
        Ok(Some(choice))
    })
}

pub fn recheck(db: &Connection, ws: &str, agent: &str, choice: &str) -> Result<()> {
    if read(db, ws, agent)? != choice || !allowed(db, ws, agent, choice)? {
        return Err(unavailable());
    }
    Ok(())
}

/// The owner may have changed the default while an earlier request waited for approval.
/// Resolve it without creating profiles, and bind it to the exact address under review.
pub fn bind(c: &Ctx, input: &Value, mut facts: Facts) -> Facts {
    let Some(agent) = c.actor.agent_id() else { return facts };
    let explicit = input["profile"].as_str();
    let own = input["own_profile"].as_bool().unwrap_or(false);
    let result = c.workspace().and_then(|ws| resolve(c, ws, explicit, own));
    let choice = match result {
        Ok(Some(v)) => v,
        Ok(None) => return facts,
        Err(e) => {
            facts.unread = Some(e);
            return facts;
        }
    };
    let label = match choice.as_str() {
        "shared" => "Shared".to_owned(),
        "own" => format!("Agent {agent}"),
        id => {
            let name = c.read(|db| {
                Ok(db.query_row(
                    "SELECT name FROM browser_profiles WHERE workspace_id=? AND id=?",
                    params![c.workspace()?, id],
                    |r| r.get::<_, String>(0),
                )?)
            });
            let Ok(name) = name else {
                facts.unread = Some(unavailable());
                return facts;
            };
            format!("{name} ({id})")
        }
    };
    facts.account = Some(label);
    facts.content = Some(crate::ops::content_hash(&[
        facts.content.as_deref().unwrap_or(""),
        input["url"].as_str().unwrap_or(""),
        agent,
        &choice,
    ]));
    facts
}
