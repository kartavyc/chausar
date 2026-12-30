//! Owner-managed folders for several agents. Ordinary workspace and Linked/
//! paths are workspace-wide, and extra_dirs grants the runtime direct disk
//! access. Neither can enforce read-only access or immediate revocation.
//! Shared:/ is invalid as a RelPath and is only served by the checked file ops.
mod contents;
pub(crate) use contents::{get, list, matches, shown, write};

use crate::paths::RelPath;
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(crate) const ROOT: &str = "Shared:/";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum SharedFolderAccess {
    Read,
    Write,
}

#[derive(Serialize, JsonSchema)]
struct SharedFolderAgent {
    id: String,
    name: String,
    active: bool,
}

#[derive(Serialize, JsonSchema)]
struct SharedFolder {
    name: String,
    path: String,
    grants: BTreeMap<String, SharedFolderAccess>,
}

#[derive(Serialize, JsonSchema)]
struct SharedFolderReview {
    workspace_id: String,
    revision: String,
    agents: Vec<SharedFolderAgent>,
    folders: Vec<SharedFolder>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSharedFolder {
    workspace_id: String,
    revision: String,
    name: String,
    create: bool,
    /// Complete, reviewed selection. An empty selection keeps the owner's files.
    grants: BTreeMap<String, SharedFolderAccess>,
}

fn denied() -> Error {
    Error::new(Code::Denied, "This shared folder is unavailable.")
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can do this."));
    }
    c.workspace()
}

fn name(raw: &str) -> Result<RelPath> {
    let path = RelPath::parse(raw)?;
    if path.components().count() != 1
        || path.as_str() != raw
        || raw.starts_with('.')
        || raw.chars().any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Err(Error::invalid("Use a simple name without a folder path."));
    }
    Ok(path)
}

fn review(db: &Connection, ws: &str) -> Result<SharedFolderReview> {
    if !db.prepare_cached("SELECT 1 FROM workspaces WHERE id=? AND state='active'")?.exists([ws])? {
        return Err(denied());
    }
    let mut roster = db.prepare_cached(
        "SELECT id,name,state='active' AND NOT hidden FROM agents
         WHERE workspace_id=? AND ((state='active' AND NOT hidden)
           OR id IN (SELECT agent_id FROM file_shared_grants WHERE workspace_id=?))
         ORDER BY name,id",
    )?;
    let agents = roster
        .query_map([ws, ws], |r| Ok(SharedFolderAgent { id: r.get(0)?, name: r.get(1)?, active: r.get(2)? }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut folders = vec![];
    let mut revisions = vec![];
    let mut q =
        db.prepare_cached("SELECT name,revision FROM file_shared_folders WHERE workspace_id=? ORDER BY key")?;
    let mut rows = q.query([ws])?;
    while let Some(r) = rows.next()? {
        let name: String = r.get(0)?;
        revisions.push(r.get::<_, String>(1)?);
        let grants = db
            .prepare_cached(
                "SELECT g.agent_id,g.access FROM file_shared_grants g
                 JOIN agents a ON a.id=g.agent_id AND a.workspace_id=g.workspace_id
                 WHERE g.workspace_id=? AND g.folder=?",
            )?
            .query_map([ws, &name], |r| {
                Ok((
                    r.get(0)?,
                    if r.get::<_, String>(1)? == "write" {
                        SharedFolderAccess::Write
                    } else {
                        SharedFolderAccess::Read
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        folders.push(SharedFolder { path: format!("{ROOT}{name}"), name, grants });
    }
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&(ws, &agents, &folders, revisions))?));
    Ok(SharedFolderReview { workspace_id: ws.into(), revision, agents, folders })
}

fn set(c: &Ctx, i: SetSharedFolder) -> Result<SharedFolderReview> {
    let ws = owner(c)?;
    let folder = name(&i.name)?;
    c.write(|tx| {
        let current = review(tx, ws)?;
        let before = current.folders.iter().find(|f| f.name == i.name);
        if ws != i.workspace_id || current.revision != i.revision || i.create == before.is_some() {
            return Err(Error::conflict("Folder access changed. Review it again."));
        }
        for (id, access) in &i.grants {
            if !current.agents.iter().any(|a| {
                a.id == *id && (a.active || before.is_some_and(|f| f.grants.get(id) == Some(access)))
            }) {
                return Err(denied());
            }
        }
        let revision = new_id("share");
        if i.create {
            if tx
                .prepare_cached("SELECT 1 FROM file_shared_folders WHERE workspace_id=? AND key=?")?
                .exists(params![ws, folder.key()])?
            {
                return Err(Error::conflict("This folder name is already in use."));
            }
            tx.execute(
                "INSERT INTO file_shared_folders VALUES(?,?,?,?,?)",
                params![ws, i.name, folder.key(), revision, tx.now],
            )?;
        } else {
            tx.execute(
                "UPDATE file_shared_folders SET revision=? WHERE workspace_id=? AND name=?",
                params![revision, ws, i.name],
            )?;
            tx.execute("DELETE FROM file_shared_grants WHERE workspace_id=? AND folder=?", [ws, &i.name])?;
        }
        for (id, access) in i.grants {
            let level = if access == SharedFolderAccess::Write { "write" } else { "read" };
            tx.execute("INSERT INTO file_shared_grants VALUES(?,?,?,?)", params![ws, i.name, id, level])?;
        }
        tx.emit(NewEvent::new(ws, "files", "shared_access", ws, json!({})))?;
        review(tx, ws)
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("files.shared_folders", "Review shared folders").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&snapshot, ws)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "files.set_shared_folder", "Set shared folder access").ui_only().owner_only(),
        |c: Ctx, i: SetSharedFolder| async move { set(&c, i) },
    );
}
