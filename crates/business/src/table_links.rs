//! The owner can put an existing table on another agent's list. This does not
//! copy rows, alter its schema or participate in authorization.
use crate::types;
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, DONE, Effect, Empty, Error, Facts, Ms, NewEvent, Op, Result, Setup, json_col,
    new_id, policy,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
struct TableLinks {
    revision: String,
    recipients: BTreeSet<String>,
}

#[derive(Serialize, JsonSchema)]
struct AgentTableLinks {
    workspace_id: String,
    tables: BTreeMap<String, TableLinks>,
    eligible: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetTableLink {
    workspace_id: String,
    table: String,
    version: u32,
    revision: String,
    creator_id: String,
    creator_name: Option<String>,
    recipient_id: String,
    recipient_name: Option<String>,
    share: bool,
}

fn owner(c: &Ctx) -> Result<&str> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the workspace owner can manage table links."));
    }
    c.workspace()
}

fn links(db: &Connection, ws: &str) -> Result<BTreeMap<String, TableLinks>> {
    let mut q = db.prepare_cached(
        "SELECT name, agent_links FROM object_types WHERE workspace_id=? AND agent_links<>'{}'",
    )?;
    let rows = q.query_map([ws], |r| Ok((r.get(0)?, json_col(r, "agent_links")?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn highlight(db: &Connection, ws: &str, agent: &str, kinds: &mut [types::TypeDef]) -> Result<()> {
    let tables = links(db, ws)?;
    for kind in kinds {
        if kind.schema_agent_id.is_some()
            && tables.get(&kind.name).is_some_and(|l| l.recipients.contains(agent))
        {
            kind.shared_with_me = Some(true);
        }
    }
    Ok(())
}

// A link should be useful without asking for additional tools or approvals.
// A future query still goes through normal dispatch, with its actual authors.
fn eligible(db: &Connection, ws: &str, now: Ms, id: &str, tools: &[String]) -> Result<bool> {
    for tool in ["objects.types", "objects.query"] {
        if !tools.is_empty()
            && !tools.iter().any(|rule| rule.strip_suffix('*').map_or(rule == tool, |p| tool.starts_with(p)))
        {
            return Ok(false);
        }
        let question = policy::Question {
            workspace_id: ws,
            agent_id: Some(id),
            workflow_id: None,
            authors: &[],
            tool,
            usual: Effect::Read,
            effect: Effect::Read,
            facts: &Facts::default(),
            autonomy: Autonomy::Suggest,
            timezone: "UTC",
        };
        if policy::recheck(db, now, &question)?.rule != policy::Rule::Allow {
            return Ok(false);
        }
    }
    Ok(true)
}

fn candidates(db: &Connection, ws: &str, now: Ms, only: Option<&str>) -> Result<Vec<String>> {
    let mut q = db.prepare_cached(
        "SELECT id,coalesce(profile->'$.tools','[]') AS tools FROM agents
         WHERE workspace_id=?1 AND state='active' AND hidden=0 AND (?2 IS NULL OR id=?2)",
    )?;
    let mut rows = q.query(params![ws, only])?;
    let mut ids = vec![];
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        if eligible(db, ws, now, &id, &json_col::<Vec<String>>(r, "tools")?)? {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn changed() -> Error {
    Error::conflict("The table, agent or sharing settings changed. Open the table again to review them.")
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("objects.table_links", "Review agent table links").owner_only().ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                Ok(AgentTableLinks {
                    workspace_id: ws.into(),
                    tables: links(db, ws)?,
                    eligible: candidates(db, ws, c.k.now(), None)?,
                })
            })
        },
    );
    s.ops.add(
        Op::write("objects.set_table_link", "Change an agent table link").owner_only().ui_only(),
        |c: Ctx, i: SetTableLink| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                if i.workspace_id != ws || i.creator_id == i.recipient_id {
                    return Err(changed());
                }
                let kind = types::get(tx, ws, &i.table)?;
                if kind.version != i.version || kind.schema_agent_id.as_ref() != Some(&i.creator_id) {
                    return Err(changed());
                }
                let name = |id: &str| {
                    tx.query_row("SELECT name FROM agents WHERE workspace_id=? AND id=?", [ws, id], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()
                };
                if name(&i.creator_id)? != i.creator_name || name(&i.recipient_id)? != i.recipient_name {
                    return Err(changed());
                }
                let mut current: TableLinks = tx.query_row(
                    "SELECT agent_links FROM object_types WHERE workspace_id=? AND name=?",
                    [ws, &i.table],
                    |r| json_col(r, "agent_links"),
                )?;
                if current.revision != i.revision || current.recipients.contains(&i.recipient_id) == i.share {
                    return Err(changed());
                }
                if i.share {
                    if i.creator_name.is_none()
                        || candidates(tx, ws, tx.now, Some(&i.recipient_id))?.is_empty()
                    {
                        return Err(changed());
                    }
                    current.recipients.insert(i.recipient_id);
                } else {
                    // Cleanup stays possible after either agent goes away or loses tools.
                    current.recipients.remove(&i.recipient_id);
                }
                current.revision = new_id("tl");
                tx.execute(
                    "UPDATE object_types SET agent_links=? WHERE workspace_id=? AND name=?",
                    params![serde_json::to_string(&current)?, ws, i.table],
                )?;
                tx.emit(NewEvent::new(ws, "object_types", "links_changed", &i.table, serde_json::json!({})))?;
                Ok(DONE)
            })
        },
    );
}
