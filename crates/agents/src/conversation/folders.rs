//! Host-only folder grants for one main team chat and its discussions.

use crate::{agent::dirs, queue::openai};
use chausar_kernel::{ById, Code, Ctx, Effect, Error, Op, Result, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const LIMIT: usize = 8;
const REVIEW_LIMIT: usize = 128;

#[derive(Serialize, Deserialize)]
pub(super) struct Root {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) dev: u64,
    pub(super) ino: u64,
    // Older grants may have only the device and inode. Where supported,
    // creation time also distinguishes a directory created with a reused inode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<Duration>,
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

#[derive(Serialize, JsonSchema)]
struct ChannelFolderReview {
    review: String,
    folders: Vec<OwnerFolder>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewChannelFolders {
    id: String,
    revision: String,
    paths: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetChannelFolders {
    id: String,
    revision: String,
    paths: Vec<String>,
    /// Required for a nonempty list. Use the token from conversations.review_channel_folders.
    review: Option<String>,
}

struct PendingReview {
    token: String,
    fingerprint: [u8; 32],
    ids: Vec<String>,
}

// The token is local to one engine. Keep only fingerprints and grant IDs in memory.
#[derive(Default)]
struct Reviews(Mutex<VecDeque<PendingReview>>);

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
fn directory_identity(meta: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn directory_identity(_: &Metadata) -> Option<(u64, u64)> {
    None
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    directory_identity(&path.metadata().ok()?)
}

fn project(db: &Connection, path: &str) -> Option<Root> {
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
    let meta = real.symlink_metadata().ok()?;
    let (dev, ino) = directory_identity(&meta)?;
    let created = created_at(&meta);
    let name = real.file_name()?.to_str()?.to_owned();
    let root = Root { id: String::new(), name, path: real, dev, ino, created };
    super::folder_access::can_open(&root).then_some(root)
}

fn created_at(meta: &Metadata) -> Option<Duration> {
    meta.created().ok()?.duration_since(UNIX_EPOCH).ok()
}

impl Root {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn matches_open_directory(&self, meta: &Metadata) -> bool {
        directory_identity(meta) == Some((self.dev, self.ino))
            && self.created.is_none_or(|expected| created_at(meta) == Some(expected))
    }
}

fn same_directory(saved: &Root, current: &Root) -> bool {
    saved.path == current.path
        && (saved.dev, saved.ino) == (current.dev, current.ino)
        && saved.created.is_none_or(|created| current.created == Some(created))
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
    root.path.to_str().and_then(|p| project(db, p)).is_some_and(|current| {
        same_directory(root, &current) && !links.iter().any(|link| overlaps(&current.path, link))
    })
}

/// Resolve the saved roots in the current database snapshot. The caller checks
/// the run's conversation, membership and rights before opening a root by identity.
pub(super) fn roots(
    db: &Connection,
    ws: &str,
    channel_id: &str,
    requested: Option<&str>,
) -> Result<Vec<Root>> {
    // Select in memory before resolving any paths. A read on one volume must
    // not touch the other shares, which may have gone offline during the turn.
    let mut saved = recorded_roots(db, ws, channel_id)?;
    if let Some(wanted) = requested {
        saved.retain(|root| root.id == wanted);
    }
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

fn owner_folders(roots: Vec<Root>, availability: Vec<bool>) -> Vec<OwnerFolder> {
    roots
        .into_iter()
        .zip(availability)
        .map(|(r, available)| OwnerFolder { id: r.id, name: r.name, path: r.path, available })
        .collect()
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

fn check_limit(paths: &[String]) -> Result<()> {
    if paths.len() > LIMIT {
        return Err(Error::invalid("Choose up to eight folders for this team chat."));
    }
    Ok(())
}

fn current(
    db: &Connection,
    ws: &str,
    id: &str,
    expected: &str,
    paths: &[String],
) -> Result<(Vec<Root>, Vec<bool>, Vec<PathBuf>)> {
    let Some((previous, saved)) = saved(db, ws, id)? else { return Err(changed()) };
    let links = if saved.is_empty() && paths.is_empty() { Vec::new() } else { linked(db)? };
    let availability: Vec<_> = saved.iter().map(|root| available(db, root, &links)).collect();
    if expected != revision(id, &previous, &saved, &availability)? {
        return Err(changed());
    }
    Ok((saved, availability, links))
}

fn proposal(
    db: &Connection,
    paths: &[String],
    saved: &[Root],
    availability: &[bool],
    links: &[PathBuf],
) -> Result<Vec<Root>> {
    let unavailable = || Error::invalid("Remove unavailable folders before saving.");
    let mut picked: Vec<Root> = Vec::with_capacity(paths.len());
    for requested in paths {
        if saved.iter().zip(availability).any(|(root, valid)| root.path == Path::new(requested) && !valid) {
            return Err(unavailable());
        }
        let mut root = project(db, requested).ok_or_else(invalid_folder)?;
        if let Some((old, valid)) = saved.iter().zip(availability).find(|(old, _)| old.path == root.path) {
            if !valid {
                return Err(unavailable());
            }
            if !same_directory(old, &root) {
                return Err(changed());
            }
            root.id = old.id.clone();
        }
        if links.iter().any(|link| overlaps(&root.path, link)) {
            return Err(invalid_folder());
        }
        if picked.iter().any(|other| overlaps(&root.path, &other.path)) {
            return Err(Error::invalid("Choose folders that do not overlap."));
        }
        picked.push(root);
    }
    Ok(picked)
}

fn fingerprint(ws: &str, id: &str, revision: &str, picked: &[Root]) -> Result<[u8; 32]> {
    Ok(Sha256::digest(serde_json::to_vec(&(ws, id, revision, picked))?).into())
}

fn review(c: &Ctx, reviews: &Reviews, i: ReviewChannelFolders) -> Result<ChannelFolderReview> {
    owner(c)?;
    let ws = c.workspace()?;
    check_limit(&i.paths)?;
    let mut picked = c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let (saved, availability, links) = current(&snapshot, ws, &i.id, &i.revision, &i.paths)?;
        proposal(&snapshot, &i.paths, &saved, &availability, &links)
    })?;
    let fingerprint = fingerprint(ws, &i.id, &i.revision, &picked)?;
    for root in &mut picked {
        if root.id.is_empty() {
            root.id = uuid::Uuid::new_v4().simple().to_string();
        }
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    let ids = picked.iter().map(|root| root.id.clone()).collect();
    let availability = vec![true; picked.len()];
    let mut pending = reviews.0.lock().unwrap_or_else(|e| e.into_inner());
    if pending.len() == REVIEW_LIMIT {
        pending.pop_front();
    }
    pending.push_back(PendingReview { token: token.clone(), fingerprint, ids });
    Ok(ChannelFolderReview { review: token, folders: owner_folders(picked, availability) })
}

fn save(c: &Ctx, reviews: &Reviews, i: SetChannelFolders) -> Result<ChannelFolders> {
    owner(c)?;
    let ws = c.workspace()?;
    check_limit(&i.paths)?;
    c.write(|tx| {
        let (saved, availability, links) = current(tx, ws, &i.id, &i.revision, &i.paths)?;
        let mut picked = Vec::new();
        if !i.paths.is_empty() || i.review.is_some() {
            let token = i.review.as_deref().ok_or_else(changed)?;
            picked = proposal(tx, &i.paths, &saved, &availability, &links).map_err(|_| changed())?;
            if !picked.iter().zip(&i.paths).all(|(root, path)| root.path.to_str() == Some(path.as_str())) {
                return Err(changed());
            }
            let fingerprint = fingerprint(ws, &i.id, &i.revision, &picked)?;
            let pending = reviews.0.lock().unwrap_or_else(|e| e.into_inner());
            let review = pending
                .iter()
                .find(|review| review.token == token && review.fingerprint == fingerprint)
                .ok_or_else(changed)?;
            for (root, id) in picked.iter_mut().zip(&review.ids) {
                root.id.clone_from(id);
            }
        }
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let availability = vec![true; picked.len()];
        let revision = revision(&i.id, &generation, &picked, &availability)?;
        tx.execute(
            "INSERT INTO channel_folders(conversation_id, revision, folders) VALUES(?,?,?)
             ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders=excluded.folders",
            params![i.id, generation, serde_json::to_string(&picked)?],
        )?;
        Ok(ChannelFolders { revision, folders: owner_folders(picked, availability) })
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
                Ok(ChannelFolders { revision, folders: owner_folders(saved, availability) })
            })
        },
    );
    let reviews = Arc::new(Reviews::default());
    let pending = reviews.clone();
    s.ops.add(
        Op::read("conversations.review_channel_folders", "Review team chat folders").ui_only().owner_only(),
        move |c: Ctx, i: ReviewChannelFolders| {
            let pending = pending.clone();
            async move { review(&c, &pending, i) }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_channel_folders", "Change team chat folders")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: SetChannelFolders| {
            let reviews = reviews.clone();
            async move { save(&c, &reviews, i) }
        },
    );
}

#[cfg(all(test, unix))]
mod tests;
