//! Host-only folder grants for one main team chat and its discussions.

mod disk;
mod links;
use crate::{agent::dirs, queue::openai};
use chausar_kernel::{ById, Code, Ctx, Effect, Error, Op, Result, Setup, Tx};
use disk::Scope;
use links::Directory;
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

#[derive(PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(PartialEq, Eq)]
struct Saved {
    generation: String,
    roots: Vec<Root>,
}

fn saved(db: &Connection, ws: &str, id: &str) -> Result<Option<Saved>> {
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
    let Some((generation, folders)) = row else { return Ok(None) };
    if openai::private_chat(db, id)? {
        return Ok(None);
    }
    Ok(Some(Saved { generation, roots: serde_json::from_str(&folders)? }))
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

#[derive(PartialEq, Eq)]
struct DiskInputs {
    database: Option<PathBuf>,
    linked: Vec<PathBuf>,
    closed: Vec<PathBuf>,
}

impl DiskInputs {
    fn read(db: &Connection) -> Result<Self> {
        Ok(Self {
            database: dirs::database_home(db),
            linked: links::paths(db)?,
            closed: chausar_providers::jail::closed(),
        })
    }

    fn scope(&self) -> Option<Arc<Scope>> {
        Scope::load(self.database.clone(), self.linked.clone(), self.closed.clone())
    }
}

fn available(root: &Root, scope: &Option<Arc<Scope>>) -> bool {
    root.path
        .to_str()
        .and_then(|p| scope.as_ref()?.project(p))
        .is_some_and(|(current, _)| same_directory(root, &current))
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
    let scope = DiskInputs::read(db)?.scope();
    Ok(saved.into_iter().filter(|root| available(root, &scope)).collect())
}

/// Check for revocation inside the writer without touching the filesystem.
/// The caller must also have resolved the same root with `roots` and checked its open descriptor.
pub(super) fn recorded_roots(db: &Connection, ws: &str, channel_id: &str) -> Result<Vec<Root>> {
    Ok(saved(db, ws, channel_id)?.map_or_else(Vec::new, |saved| saved.roots))
}

fn revision(id: &str, generation: &str, roots: &[Root], mask: u8) -> Result<String> {
    let key = serde_json::to_vec(&(id, generation, roots, mask))?;
    Ok(format!("{mask:02x}.{}", hex::encode(Sha256::digest(key))))
}

impl Saved {
    fn observed(&self, id: &str, expected: &str) -> Result<u8> {
        // The revision changes when availability changes, but its observed flags can
        // be verified against the saved generation without consulting any mount.
        let mask = expected
            .split_once('.')
            .and_then(|(mask, _)| u8::from_str_radix(mask, 16).ok())
            .ok_or_else(changed)?;
        if revision(id, &self.generation, &self.roots, mask)? != expected {
            return Err(changed());
        }
        Ok(mask)
    }
}

fn owner_folders(roots: Vec<Root>, availability: Vec<bool>) -> Vec<OwnerFolder> {
    roots
        .into_iter()
        .zip(availability)
        .map(|(r, available)| OwnerFolder { id: r.id, name: r.name, path: r.path, available })
        .collect()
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

fn availability_mask(availability: &[bool]) -> u8 {
    availability.iter().enumerate().filter(|(_, available)| **available).fold(0, |mask, (n, _)| mask | 1 << n)
}

fn proposal(paths: &[String], saved: &[Root], observed: u8, scope: &Arc<Scope>) -> Result<Vec<Root>> {
    let unavailable = || Error::invalid("Remove unavailable folders before saving.");
    let was_available = |n: usize| observed & (1 << n) != 0;
    let mut picked: Vec<(Root, Directory)> = Vec::with_capacity(paths.len());
    for requested in paths {
        if saved.iter().enumerate().any(|(n, root)| root.path == Path::new(requested) && !was_available(n)) {
            return Err(unavailable());
        }
        let (mut root, directory) = scope.project(requested).ok_or_else(invalid_folder)?;
        if let Some((n, old)) = saved
            .iter()
            .enumerate()
            .find(|(_, old)| old.path == root.path || (old.dev, old.ino) == (root.dev, root.ino))
        {
            if !was_available(n) {
                return Err(unavailable());
            }
            if !same_directory(old, &root) {
                return Err(changed());
            }
            root.id = old.id.clone();
        }
        if picked.iter().any(|(_, other)| directory.overlaps(other)) {
            return Err(Error::invalid("Choose folders that do not overlap."));
        }
        picked.push((root, directory));
    }
    Ok(picked.into_iter().map(|(root, _)| root).collect())
}

fn fingerprint(ws: &str, id: &str, revision: &str, picked: &[Root]) -> Result<[u8; 32]> {
    Ok(Sha256::digest(serde_json::to_vec(&(ws, id, revision, picked))?).into())
}

fn checked_proposal(
    c: &Ctx,
    ws: &str,
    id: &str,
    expected: &str,
    paths: &[String],
) -> Result<(Saved, DiskInputs, Vec<Root>)> {
    let (prior, observed, disk) = c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let prior = saved(&snapshot, ws, id)?.ok_or_else(changed)?;
        let observed = prior.observed(id, expected)?;
        Ok((prior, observed, DiskInputs::read(&snapshot)?))
    })?;
    let scope = disk.scope().ok_or_else(invalid_folder)?;
    let picked = proposal(paths, &prior.roots, observed, &scope)?;
    Ok((prior, disk, picked))
}

fn review(c: &Ctx, reviews: &Reviews, i: ReviewChannelFolders) -> Result<ChannelFolderReview> {
    owner(c)?;
    let ws = c.workspace()?;
    check_limit(&i.paths)?;
    let mut picked = if i.paths.is_empty() {
        c.read(|db| {
            let snapshot = db.unchecked_transaction()?;
            saved(&snapshot, ws, &i.id)?.ok_or_else(changed)?.observed(&i.id, &i.revision)
        })?;
        Vec::new()
    } else {
        checked_proposal(c, ws, &i.id, &i.revision, &i.paths)?.2
    };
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

fn apply_review(reviews: &Reviews, ws: &str, i: &SetChannelFolders, picked: &mut [Root]) -> Result<()> {
    let token = i.review.as_deref().ok_or_else(changed)?;
    if !picked.iter().zip(&i.paths).all(|(root, path)| root.path.to_str() == Some(path.as_str())) {
        return Err(changed());
    }
    let fingerprint = fingerprint(ws, &i.id, &i.revision, picked)?;
    let pending = reviews.0.lock().unwrap_or_else(|e| e.into_inner());
    let review = pending
        .iter()
        .find(|review| review.token == token && review.fingerprint == fingerprint)
        .ok_or_else(changed)?;
    for (root, id) in picked.iter_mut().zip(&review.ids) {
        root.id.clone_from(id);
    }
    Ok(())
}

fn store(tx: &Tx, id: &str, picked: Vec<Root>) -> Result<ChannelFolders> {
    let generation = uuid::Uuid::new_v4().simple().to_string();
    let availability = vec![true; picked.len()];
    let revision = revision(id, &generation, &picked, availability_mask(&availability))?;
    tx.execute(
        "INSERT INTO channel_folders(conversation_id, revision, folders) VALUES(?,?,?)
         ON CONFLICT(conversation_id) DO UPDATE SET revision=excluded.revision, folders=excluded.folders",
        params![id, generation, serde_json::to_string(&picked)?],
    )?;
    Ok(ChannelFolders { revision, folders: owner_folders(picked, availability) })
}

fn save(c: &Ctx, reviews: &Reviews, i: SetChannelFolders) -> Result<ChannelFolders> {
    owner(c)?;
    let ws = c.workspace()?;
    check_limit(&i.paths)?;
    if i.paths.is_empty() {
        if i.review.is_some() {
            apply_review(reviews, ws, &i, &mut [])?;
        }
        return c.write(|tx| {
            saved(tx, ws, &i.id)?.ok_or_else(changed)?.observed(&i.id, &i.revision)?;
            store(tx, &i.id, Vec::new())
        });
    }

    if i.review.is_none() {
        return Err(changed());
    }
    let (prior, disk, mut picked) =
        checked_proposal(c, ws, &i.id, &i.revision, &i.paths).map_err(|_| changed())?;
    apply_review(reviews, ws, &i, &mut picked)?;
    #[cfg(all(test, unix))]
    tests::wait_at(&i.id);
    c.write(|tx| {
        // A revoke, roster edit or workspace link can win while the disk is being checked.
        if saved(tx, ws, &i.id)?.as_ref() != Some(&prior) || DiskInputs::read(tx)? != disk {
            return Err(changed());
        }
        store(tx, &i.id, picked)
    })
}

fn list(c: &Ctx, i: ById) -> Result<ChannelFolders> {
    owner(c)?;
    let ws = c.workspace()?;
    let (saved, disk) = c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let saved =
            saved(&snapshot, ws, &i.id)?.ok_or_else(|| Error::invalid("Choose an open main team chat."))?;
        let disk = (!saved.roots.is_empty()).then(|| DiskInputs::read(&snapshot)).transpose()?;
        Ok((saved, disk))
    })?;
    let scope = disk.and_then(|disk| disk.scope());
    let availability: Vec<_> = saved.roots.iter().map(|root| available(root, &scope)).collect();
    let revision = revision(&i.id, &saved.generation, &saved.roots, availability_mask(&availability))?;
    Ok(ChannelFolders { revision, folders: owner_folders(saved.roots, availability) })
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(|_| changed())?
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.channel_folders", "See team chat folders").ui_only().owner_only(),
        |c: Ctx, i: ById| blocking(move || list(&c, i)),
    );
    let reviews = Arc::new(Reviews::default());
    let pending = reviews.clone();
    s.ops.add(
        Op::read("conversations.review_channel_folders", "Review team chat folders").ui_only().owner_only(),
        move |c: Ctx, i: ReviewChannelFolders| {
            let pending = pending.clone();
            blocking(move || review(&c, &pending, i))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_channel_folders", "Change team chat folders")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: SetChannelFolders| {
            let reviews = reviews.clone();
            async move {
                if i.paths.is_empty() {
                    save(&c, &reviews, i)
                } else {
                    blocking(move || save(&c, &reviews, i)).await
                }
            }
        },
    );
}

#[cfg(all(test, unix))]
mod tests;
