//! The owner can put an existing table on another agent's list. This does not
//! copy rows, alter its schema or participate in authorization.
use crate::{objects, types};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, DONE, Effect, Empty, Error, Facts, Ms, NewEvent, Op, Result, Setup, Tx,
    json_col, new_id, policy,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
struct TableLinks {
    revision: String,
    recipients: BTreeSet<String>,
    // Removing a catalog entry does not change a schema version, an individual
    // record's state, or the grants that already refer to the table.
    #[serde(skip_serializing_if = "Option::is_none")]
    archived_at: Option<Ms>,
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

fn archive_owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.is_local_script() || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can archive or restore tables.",
        ));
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

pub(super) fn highlight(
    db: &Connection,
    ws: &str,
    now: Ms,
    agent: &str,
    kinds: &mut [types::TypeDef],
) -> Result<()> {
    let tables = links(db, ws)?;
    if !tables.values().any(|l| l.archived_at.is_none() && l.recipients.contains(agent))
        || candidates(db, ws, now, Some(agent))?.is_empty()
    {
        return Ok(());
    }
    for kind in kinds {
        if kind.table_archived_at.is_none()
            && kind.schema_agent_id.is_some()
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

fn read_links(db: &Connection, ws: &str, table: &str) -> Result<TableLinks> {
    Ok(db.query_row(
        "SELECT agent_links FROM object_types WHERE workspace_id=? AND name=?",
        [ws, table],
        |r| json_col(r, "agent_links"),
    )?)
}

fn save_links(tx: &Tx, ws: &str, table: &str, mut links: TableLinks, event: &str) -> Result<()> {
    links.revision = new_id("tl");
    tx.execute(
        "UPDATE object_types SET agent_links=? WHERE workspace_id=? AND name=?",
        params![serde_json::to_string(&links)?, ws, table],
    )?;
    tx.emit(NewEvent::new(ws, "object_types", event, table, serde_json::json!({})))?;
    Ok(())
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TableArchiveTarget {
    workspace_id: String,
    table: String,
    version: u32,
    creator_id: String,
    creator_name: Option<String>,
    restore: bool,
}

#[derive(Serialize, JsonSchema)]
struct TableArchiveReview {
    revision: String,
    records: u64,
    archived_records: u64,
    links: usize,
    unavailable_links: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetTableArchive {
    target: TableArchiveTarget,
    revision: String,
}

// Bind every visible row revision without bringing fields into the preview or
// collecting the table in memory. Same-count edits need a new review too.
fn record_counts(db: &Connection, ws: &str, table: &str, digest: &mut Sha256) -> Result<(u64, u64)> {
    let mut q = db.prepare_cached(&format!(
        "SELECT id, version, archived_at IS NOT NULL FROM objects o
         WHERE workspace_id=? AND type=? AND {} ORDER BY created_at, seq",
        objects::live_sql("o")
    ))?;
    let mut rows = q.query([ws, table])?;
    let (mut records, mut archived) = (0, 0);
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let version: u32 = row.get(1)?;
        let hidden: bool = row.get(2)?;
        digest.update(serde_json::to_vec(&(id, version, hidden))?);
        if hidden {
            archived += 1;
        } else {
            records += 1;
        }
    }
    Ok((records, archived))
}

fn preview(
    db: &Connection,
    ws: &str,
    now: Ms,
    target: &TableArchiveTarget,
) -> Result<(TableArchiveReview, TableLinks)> {
    if target.workspace_id != ws {
        return Err(changed());
    }
    let kind = types::get(db, ws, &target.table)?;
    if kind.builtin
        || kind.managed
        || kind.managed_by.is_some()
        || kind.name != target.table
        || kind.version != target.version
        || kind.schema_agent_id.as_ref() != Some(&target.creator_id)
        || kind.table_archived_at.is_some() != target.restore
    {
        return Err(changed());
    }
    let creator = db
        .query_row(
            "SELECT name, state, updated_at FROM agents WHERE workspace_id=? AND id=?",
            [ws, &target.creator_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Ms>(2)?)),
        )
        .optional()?;
    // Deleting the creator must never strand an archived table. A namesake
    // can't stand in for it, even when the original is no longer here.
    if creator.as_ref().map(|c| &c.0) != target.creator_name.as_ref()
        || (creator.is_none() && !target.restore)
    {
        return Err(changed());
    }
    let links = read_links(db, ws, &target.table)?;
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&(target, &kind, creator, &links))?);
    let mut unavailable_links = 0;
    for id in &links.recipients {
        let unavailable = candidates(db, ws, now, Some(id))?.is_empty();
        digest.update([u8::from(unavailable)]);
        unavailable_links += usize::from(unavailable);
    }
    let (records, archived_records) = record_counts(db, ws, &target.table, &mut digest)?;
    Ok((
        TableArchiveReview {
            revision: hex::encode(digest.finalize()),
            records,
            archived_records,
            links: links.recipients.len(),
            unavailable_links,
        },
        links,
    ))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("objects.preview_table_archive", "Review archiving or restoring an agent table")
            .owner_only()
            .ui_only(),
        |c: Ctx, target: TableArchiveTarget| async move {
            let ws = archive_owner(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                Ok(preview(&snapshot, ws, c.k.now(), &target)?.0)
            })
        },
    );
    s.ops.add(
        Op::write("objects.set_table_archive", "Archive or restore an agent table").owner_only().ui_only(),
        |c: Ctx, i: SetTableArchive| async move {
            let ws = archive_owner(&c)?;
            c.write(|tx| {
                let (review, mut links) = preview(tx, ws, tx.now, &i.target)?;
                if review.revision != i.revision {
                    return Err(changed());
                }
                links.archived_at = (!i.target.restore).then_some(tx.now);
                let event = if i.target.restore { "restored" } else { "archived" };
                save_links(tx, ws, &i.target.table, links, event)?;
                Ok(DONE)
            })
        },
    );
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
                let mut current = read_links(tx, ws, &i.table)?;
                if current.revision != i.revision || current.recipients.contains(&i.recipient_id) == i.share {
                    return Err(changed());
                }
                if i.share {
                    if current.archived_at.is_some()
                        || i.creator_name.is_none()
                        || candidates(tx, ws, tx.now, Some(&i.recipient_id))?.is_empty()
                    {
                        return Err(changed());
                    }
                    current.recipients.insert(i.recipient_id);
                } else {
                    // Cleanup stays possible after either agent goes away or loses tools.
                    current.recipients.remove(&i.recipient_id);
                }
                save_links(tx, ws, &i.table, current, "links_changed")?;
                Ok(DONE)
            })
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_matches_record_visibility_and_binds_edits_even_with_the_same_count() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE objects(seq INTEGER PRIMARY KEY, id TEXT, workspace_id TEXT, type TEXT,
              version INTEGER, created_at INTEGER, archived_at INTEGER, merged_into TEXT);
             CREATE TABLE object_changes(object_id TEXT, workspace_id TEXT, kind TEXT);
             INSERT INTO objects VALUES
               (1,'live','w','booking',1,1,NULL,NULL),
               (2,'past','w','booking',2,2,3,NULL),
               (3,'folded','w','booking',2,2,3,'live'),
               (4,'gone','w','booking',1,1,NULL,NULL),
               (5,'away','other','booking',1,1,NULL,NULL),
               (6,'unrelated','w','vendor',1,1,NULL,NULL);
             INSERT INTO object_changes VALUES('gone','w','forgotten');",
        )
        .unwrap();
        let read = |table| {
            let mut digest = Sha256::new();
            let counts = record_counts(&db, "w", table, &mut digest).unwrap();
            (counts, digest.finalize())
        };
        assert_eq!(read("empty").0, (0, 0));
        let (counts, before) = read("booking");
        assert_eq!(counts, (1, 1));
        db.execute("UPDATE objects SET version=3 WHERE id IN ('gone','away','unrelated','folded')", [])
            .unwrap();
        assert_eq!(read("booking").1, before);
        db.execute("UPDATE objects SET version=3 WHERE id='past'", []).unwrap();
        assert_ne!(read("booking").1, before);
    }
}
