//! Host-only folder grants for one main team chat and its discussions.

use crate::{agent::dirs, queue::openai};
use chausar_kernel::{ById, Code, Ctx, Effect, Error, Op, Result, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const LIMIT: usize = 8;

#[derive(Serialize, Deserialize)]
pub(super) struct Root {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) dev: u64,
    pub(super) ino: u64,
}

#[derive(Serialize, JsonSchema)]
struct OwnerFolder {
    id: String,
    name: String,
    path: PathBuf,
    available: bool,
}

#[derive(Serialize, JsonSchema)]
struct ChannelFolders {
    revision: String,
    folders: Vec<OwnerFolder>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetChannelFolders {
    id: String,
    revision: String,
    paths: Vec<String>,
}

fn owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage team folders."));
    }
    Ok(())
}

fn saved(db: &Connection, ws: &str, id: &str) -> Result<Option<(String, Vec<Root>)>> {
    let row: Option<(String, String)> = db
        .prepare_cached(
            "SELECT coalesce(f.revision, ''), coalesce(f.folders, '[]') FROM conversations c
             LEFT JOIN channel_folders f ON f.conversation_id=c.id
             WHERE c.id=?1 AND c.workspace_id=?2 AND c.kind='group' AND c.state='open'
               AND c.channel_id IS NULL AND c.parent_id IS NULL AND c.origin<>'history_import'
               AND EXISTS (SELECT 1 FROM conversation_agents ca JOIN agents a ON a.id=ca.agent_id
                 WHERE ca.conversation_id=c.id AND a.workspace_id=c.workspace_id AND a.state<>'archived')",
        )?
        .query_row([id, ws], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((revision, folders)) = row else { return Ok(None) };
    if openai::private_chat(db, id)? {
        return Ok(None);
    }
    Ok(Some((revision, serde_json::from_str(&folders)?)))
}

#[cfg(unix)]
fn identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.metadata().ok()?;
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity(_: &Path) -> Option<(u64, u64)> {
    None
}

fn project(db: &Connection, path: &str) -> Option<(PathBuf, u64, u64)> {
    if path.chars().any(char::is_control) {
        return None;
    }
    let mut dirs = [path.to_owned()];
    // Only a generic validation failure leaves this module.
    dirs::resolve(db, &mut dirs).ok()?;
    let [real] = dirs;
    if real.chars().any(char::is_control) {
        return None;
    }
    let real = PathBuf::from(real);
    if !real.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let (dev, ino) = identity(&real)?;
    Some((real, dev, ino))
}

fn overlaps(a: &Path, b: &Path) -> bool {
    // Identity also catches alternate spellings on case-insensitive volumes.
    a.starts_with(b)
        || b.starts_with(a)
        || identity(b).is_some_and(|key| a.ancestors().any(|p| identity(p) == Some(key)))
        || identity(a).is_some_and(|key| b.ancestors().any(|p| identity(p) == Some(key)))
}

fn linked(db: &Connection) -> Result<Vec<PathBuf>> {
    // A workspace Link can already make the same directory available to a broader audience.
    let mut q = db.prepare_cached("SELECT DISTINCT disk_path FROM file_links")?;
    let mut paths = Vec::new();
    for raw in q.query_map([], |r| r.get::<_, String>(0))? {
        let path = PathBuf::from(raw?);
        if let Ok(real) = path.canonicalize()
            && real != path
        {
            paths.push(real);
        }
        paths.push(path);
    }
    Ok(paths)
}

fn available(db: &Connection, root: &Root, links: &[PathBuf]) -> bool {
    root.path.to_str().and_then(|p| project(db, p)).is_some_and(|(path, dev, ino)| {
        root.path == path
            && root.dev == dev
            && root.ino == ino
            && !links.iter().any(|link| overlaps(&path, link))
    })
}

/// Resolve the saved roots in the current database snapshot. The caller checks
/// the run's conversation, membership and rights before opening a root by identity.
pub(super) fn roots(db: &Connection, ws: &str, channel_id: &str) -> Result<Vec<Root>> {
    let saved = recorded_roots(db, ws, channel_id)?;
    if saved.is_empty() {
        return Ok(saved);
    }
    let links = linked(db)?;
    Ok(saved.into_iter().filter(|root| available(db, root, &links)).collect())
}

/// Check for revocation inside the writer without touching the filesystem.
/// The caller must also have resolved the same root with `roots` and checked its open descriptor.
pub(super) fn recorded_roots(db: &Connection, ws: &str, channel_id: &str) -> Result<Vec<Root>> {
    Ok(saved(db, ws, channel_id)?.map_or_else(Vec::new, |(_, roots)| roots))
}

fn revision(id: &str, saved_revision: &str, roots: &[Root], availability: &[bool]) -> Result<String> {
    // A review of a root that has since disappeared or changed identity must
    // fail even if nobody has written to this table in the meantime.
    let key = serde_json::to_vec(&(id, saved_revision, roots, availability))?;
    Ok(hex::encode(Sha256::digest(key)))
}

fn response(revision: String, roots: Vec<Root>, availability: Vec<bool>) -> ChannelFolders {
    let folders = roots
        .into_iter()
        .zip(availability)
        .map(|(r, available)| OwnerFolder { id: r.id, name: r.name, path: r.path, available })
        .collect();
    ChannelFolders { revision, folders }
}

fn channel(db: &Connection, ws: &str, id: &str) -> Result<(String, Vec<Root>)> {
    saved(db, ws, id)?.ok_or_else(|| Error::invalid("Choose an open main team chat."))
}

fn changed() -> Error {
    Error::conflict("The team or its folders changed. Review them and try again.")
}

fn invalid_folder() -> Error {
    Error::invalid("Choose an existing project folder outside private settings and workspace links.")
}

fn save(c: &Ctx, i: SetChannelFolders) -> Result<ChannelFolders> {
    owner(c)?;
    let ws = c.workspace()?;
    if i.paths.len() > LIMIT {
        return Err(Error::invalid("Choose up to eight folders for this team chat."));
    }
    c.write(|tx| {
        let Some((previous, saved)) = saved(tx, ws, &i.id)? else { return Err(changed()) };
        let links = if saved.is_empty() && i.paths.is_empty() { Vec::new() } else { linked(tx)? };
        let availability: Vec<_> = saved.iter().map(|root| available(tx, root, &links)).collect();
        if i.revision != revision(&i.id, &previous, &saved, &availability)? {
            return Err(changed());
        }
        let mut picked: Vec<Root> = Vec::new();
        for requested in &i.paths {
            let requested_path = Path::new(requested);
            let old = saved.iter().zip(&availability).find(|(root, _)| root.path.as_path() == requested_path);
            if old.is_some_and(|(_, valid)| !*valid) {
                return Err(Error::invalid("Remove unavailable folders before saving."));
            }
            let (path, dev, ino) = project(tx, requested).ok_or_else(invalid_folder)?;
            if path.as_path() != requested_path || links.iter().any(|link| overlaps(&path, link)) {
                return Err(invalid_folder());
            }
            if picked.iter().any(|root| overlaps(&path, &root.path)) {
                return Err(Error::invalid("Choose folders that do not overlap."));
            }
            let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(invalid_folder)?.to_owned();
            let id = if let Some((old, _)) = old {
                if (old.dev, old.ino) != (dev, ino) {
                    return Err(changed());
                }
                old.id.clone()
            } else {
                uuid::Uuid::new_v4().simple().to_string()
            };
            picked.push(Root { id, name, path, dev, ino });
        }
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let availability = vec![true; picked.len()];
        let revision = revision(&i.id, &generation, &picked, &availability)?;
        tx.execute(
            "INSERT INTO channel_folders(conversation_id, revision, folders) VALUES(?,?,?)
             ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders=excluded.folders",
            params![i.id, generation, serde_json::to_string(&picked)?],
        )?;
        Ok(response(revision, picked, availability))
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.channel_folders", "See team chat folders").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            owner(&c)?;
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let (generation, saved) = channel(&snapshot, ws, &i.id)?;
                let links = if saved.is_empty() { Vec::new() } else { linked(&snapshot)? };
                let availability: Vec<_> =
                    saved.iter().map(|root| available(&snapshot, root, &links)).collect();
                let revision = revision(&i.id, &generation, &saved, &availability)?;
                Ok(response(revision, saved, availability))
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_channel_folders", "Change team chat folders")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetChannelFolders| async move { save(&c, i) },
    );
}

#[cfg(all(test, unix))]
mod tests;
