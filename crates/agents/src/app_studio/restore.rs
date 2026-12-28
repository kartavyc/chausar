//! Putting a whole app project back to a saved version.
//!
//! Going back is several file changes, not one. The version to go to is recorded with the state before
//! it, in one transaction, and that record goes away with the last step. If it is still there when
//! Chausar looks again, the project goes back to how it was before the restore began.
use super::tree::{APP, MAX_FILES, PROJECT, Tree, entries, folder, insert, is_file, live, mark, newest};
use super::tree::{on_disk, save, saved, too_many};
use super::{active, blueprint, bound_chat, busy, history, lease, person, project_chat, stale};
use chausar_files::{
    Store, blocking, kept,
    model::{File, SnapshotEntry},
    paths::{Located, RelPath, key_of},
    store::{WriteOpts, hash_file},
    terminals,
};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Ms, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// The id of the one record of a restore under way.
const PENDING: &str = "studio_snap_pending-";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AppStudioRestoreIn")]
pub(super) struct RestoreIn {
    slug: String,
    version: String,
    /// The state of the project that was reviewed. Any later file change refuses the restore.
    current: String,
    undo: Option<bool>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioRestored")]
pub(super) struct Restored {
    version: String,
    /// The project as it was just before, to undo this.
    previous: String,
}

pub(super) struct Pending {
    to: Vec<SnapshotEntry>,
    /// Absent when a file it names was deleted for good in the meantime.
    before: Option<Vec<SnapshotEntry>>,
}

pub(super) fn pending(db: &Connection, ws: &str, slug: &str) -> Result<Option<Pending>> {
    let found: Option<(String, Ms)> = db
        .query_row(
            "SELECT entries,created_at FROM file_snapshots
             WHERE workspace_id=? AND path=? AND id GLOB 'studio_snap_pending-*'",
            params![ws, folder(slug)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((to, at)) = found else { return Ok(None) };
    let before = newest(db, ws, slug, at)?.map(|raw| serde_json::from_str(&raw)).transpose()?;
    Ok(Some(Pending { to: serde_json::from_str(&to)?, before }))
}

fn close_pending(tx: &Tx, ws: &str, slug: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM file_snapshots WHERE workspace_id=? AND path=? AND id GLOB 'studio_snap_pending-*'",
        params![ws, folder(slug)],
    )?;
    Ok(())
}

/// Commands an agent left running in the project can write to it at any time.
fn commands(db: &Connection, ws: &str, slug: &str) -> Result<()> {
    let mut q = db.prepare_cached(
        "SELECT cwd FROM terminals WHERE workspace_id=? AND state='running' AND by<>'owner'",
    )?;
    let root = RelPath::parse(&folder(slug))?;
    for cwd in q.query_map([ws], |r| r.get::<_, String>(0))? {
        if RelPath::parse(&cwd?).is_ok_and(|dir| dir.within(&root)) {
            return Err(busy());
        }
    }
    Ok(())
}

/// project.json ties the folder to its chat. It stays as it is now, whichever version comes back.
pub(super) fn keep_identity(
    slug: &str,
    now: &[SnapshotEntry],
    then: Vec<SnapshotEntry>,
) -> Vec<SnapshotEntry> {
    now.iter()
        .filter(|e| is_file(e, slug, PROJECT))
        .cloned()
        .chain(then.into_iter().filter(|e| !is_file(e, slug, PROJECT)))
        .collect()
}

pub(super) type Step = (Option<SnapshotEntry>, Option<SnapshotEntry>);

/// What differs between two states, removals first so a file can take the place of a folder.
pub(super) fn steps(from: &[SnapshotEntry], to: &[SnapshotEntry]) -> Vec<Step> {
    let mut all: BTreeMap<String, Step> = BTreeMap::new();
    for e in from {
        all.entry(key_of(&e.path)).or_default().0 = Some(e.clone());
    }
    for e in to {
        all.entry(key_of(&e.path)).or_default().1 = Some(e.clone());
    }
    let sha = |e: &Option<SnapshotEntry>| e.as_ref().map(|e| e.sha256.clone());
    let mut out: Vec<Step> = all.into_values().filter(|(a, b)| sha(a) != sha(b)).collect();
    out.sort_by_key(|(_, next)| next.is_some());
    out
}

/// Whether the file store still has this content, so a step to it, or back from it, can be taken.
fn kept_bytes(store: &Store, e: &SnapshotEntry) -> Result<std::path::PathBuf> {
    let path = store.blob_path(&e.sha256)?;
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == e.size) {
        return Err(Error::not_found("app version", &e.file_id));
    }
    Ok(path)
}

/// Write one file of a version over the revision that was just looked at.
fn put(store: &Store, by: &str, ws: &str, e: &SnapshotEntry, now: Option<&File>, note: &str) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!(".chausar-studio-{}", uuid::Uuid::new_v4().simple()));
    let done = (|| {
        std::fs::copy(kept_bytes(store, e)?, &tmp)?;
        if hash_file(&tmp)? != (e.sha256.clone(), e.size) {
            return Err(Error::not_found("app version", &e.file_id));
        }
        let opts = WriteOpts { expect_version: Some(now.map_or(0, |f| f.version)), note: Some(note.into()) };
        store.adopt(by, ws, &e.path, &tmp, opts)
    })();
    let _ = std::fs::remove_file(&tmp);
    done.map(drop)
}

struct Plan {
    ws: String,
    slug: String,
    conversation: String,
    from: Vec<SnapshotEntry>,
    to: Vec<SnapshotEntry>,
    previous: String,
}

/// Look at everything first. Then, in one transaction with the last look, record what is about to happen.
fn prepare(c: &Ctx, i: &RestoreIn) -> Result<Plan> {
    let store = Store::new(c.k.clone());
    let tree = Tree::open(c, &store, &i.slug)?;
    let (ws, slug) = (&tree.ws, &i.slug);
    let target = c.read(|db| {
        project_chat(db, ws, slug, &tree.conversation)?;
        saved(db, ws, slug, &i.version)
    })?;
    if mark(&tree.files)? != i.current {
        return Err(tree.stale());
    }
    if tree.files.len() > MAX_FILES {
        return Err(too_many());
    }
    let from = entries(&tree.files);
    let to = keep_identity(slug, &from, target);
    let app = to.iter().find(|e| is_file(e, slug, APP)).ok_or_else(history::bad_project)?;
    if app.size > history::MAX_BLUEPRINT {
        return Err(history::bad_project());
    }
    let text = std::fs::read_to_string(kept_bytes(&store, app)?).map_err(|_| history::bad_project())?;
    blueprint::parse(&text)?;
    let todo = steps(&from, &to);
    if todo.is_empty() {
        return Err(Error::new(Code::NotAllowedNow, "This change leaves the app as it is."));
    }
    // Both ways: nothing moves unless it could also be moved back.
    for entry in todo.iter().flat_map(|(was, next)| [was, next]).flatten() {
        kept_bytes(&store, entry)?;
    }
    terminals::busy::check(c, &json!({"path": folder(slug)}))?;
    let roots = store.roots(ws)?;
    let previous = c.write(|tx| {
        active(c)?;
        project_chat(tx, ws, slug, &tree.conversation)?;
        commands(tx, ws, slug)?;
        let now = live(tx, ws, slug)?;
        if mark(&now)? != i.current || !on_disk(&roots, &now)? {
            return Err(tree.stale());
        }
        for e in todo.iter().filter_map(|(was, _)| was.as_ref()) {
            kept::refuse_key(tx, ws, &key_of(&e.path), &e.path)?;
        }
        let previous = save(tx, c, ws, slug, &from, "Before project restore")?;
        let label = "Restoring project version";
        insert(tx, PENDING, ws, slug, &to, label, &c.actor.to_string(), tx.now)?;
        Ok(previous)
    })?;
    Ok(Plan { ws: tree.ws, slug: tree.slug, conversation: tree.conversation, from, to, previous })
}

/// Put a removed file's empty folders away too, never the project folder itself.
fn remove(store: &Store, by: &str, ws: &str, loc: &Located, file: &File) -> Result<()> {
    let seen = (file.id.clone(), file.version, file.sha256.clone());
    store.remove_held(by, ws, &file.path, &move |db, files| {
        kept::refuse_any(db, files)?;
        match files {
            [f] if (&f.id, f.version, &f.sha256) == (&seen.0, seen.1, &seen.2) => Ok(()),
            _ => Err(stale(seen.1)),
        }
    })?;
    let inside = loc.rel.components().count().saturating_sub(3);
    for dir in loc.disk.ancestors().skip(1).take(inside) {
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
    }
    Ok(())
}

/// Move the files of one state to another. A file that is in neither state was changed by someone
/// else: that stops a restore, and going back leaves it alone.
fn settle(c: &Ctx, ws: &str, from: &[SnapshotEntry], to: &[SnapshotEntry], back: bool) -> Result<()> {
    let store = Store::new(c.k.clone());
    let by = c.actor.to_string();
    for (was, next) in steps(from, to) {
        let Some(path) = next.as_ref().or(was.as_ref()).map(|e| e.path.clone()) else { continue };
        if !back {
            // The person may have lost access, or stopped it, since the last file.
            c.write(|_| active(c))?;
        }
        let loc = store.locate(ws, &path)?;
        let now = store.sync(ws, &loc, "outside")?;
        let sha = now.as_ref().map(|f| f.sha256.as_str());
        if sha == next.as_ref().map(|e| e.sha256.as_str()) {
            continue;
        }
        if sha != was.as_ref().map(|e| e.sha256.as_str()) {
            if back {
                continue;
            }
            return Err(stale(now.map_or(0, |f| f.version)));
        }
        let Some(entry) = next else {
            if let Some(file) = &now {
                remove(&store, &by, ws, &loc, file)?;
            }
            continue;
        };
        // A folder with nothing in it may be in the way. One that holds anything stays, and the
        // write refuses.
        if loc.disk.is_dir() {
            let _ = std::fs::remove_dir(&loc.disk);
        }
        let note = if back { "Undid an unfinished project restore" } else { "Restored with the project" };
        put(&store, &by, ws, &entry, now.as_ref(), note)?;
    }
    Ok(())
}

/// Every file is as the version has it, and nothing else appeared: that is the new version.
fn finish(c: &Ctx, plan: &Plan, label: &str) -> Result<String> {
    let store = Store::new(c.k.clone());
    let (ws, slug) = (&plan.ws, &plan.slug);
    store.reconcile(ws, &RelPath::parse(&folder(slug))?)?;
    let roots = store.roots(ws)?;
    c.write(|tx| {
        bound_chat(tx, ws, slug, &plan.conversation)?;
        let now = live(tx, ws, slug)?;
        if !steps(&entries(&now), &plan.to).is_empty() || !on_disk(&roots, &now)? {
            let app = now.iter().find(|f| is_file(&f.entry, slug, APP));
            return Err(stale(app.map_or(0, |f| f.version)));
        }
        close_pending(tx, ws, slug)?;
        save(tx, c, ws, slug, &entries(&now), label)
    })
}

/// Undo a restore that never finished. The caller holds the project's lease.
pub(super) async fn recover(k: &Kernel, ws: &str, slug: &str) -> Result<()> {
    let c = k.ctx(Actor::system("app_studio"), Some(ws));
    let (ws, slug) = (ws.to_string(), slug.to_string());
    blocking(move || {
        let Some(open) = c.k.db().read(|db| pending(db, &ws, &slug))? else { return Ok(()) };
        if let Some(before) = &open.before {
            settle(&c, &ws, &open.to, before, true)?;
        }
        c.k.db().write(|tx| close_pending(tx, &ws, &slug))
    })
    .await
}

/// Undo restores that were under way when Chausar stopped.
pub(crate) async fn recover_all(k: &Kernel) {
    let open = k.db().read(|db| {
        let files: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='file_snapshots')",
            [],
            |r| r.get(0),
        )?;
        if !files {
            return Ok(vec![]);
        }
        let mut q = db.prepare(
            "SELECT DISTINCT workspace_id,path FROM file_snapshots WHERE id GLOB 'studio_snap_pending-*'",
        )?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    });
    for (ws, path) in open.unwrap_or_else(|err| {
        tracing::warn!(error = ?err, "could not look for unfinished app project restores");
        vec![]
    }) {
        let Some(slug) = path.strip_prefix("App Studio/") else { continue };
        let undone = match lease(k, &ws, slug) {
            Ok(_lease) => recover(k, &ws, slug).await,
            Err(err) => Err(err),
        };
        if let Err(err) = undone {
            tracing::warn!(error = ?err, "an unfinished app project restore is still to be undone");
        }
    }
}

/// `recover`, when nothing else is at work in the project.
pub(super) async fn recover_idle(c: &Ctx, slug: &str) -> Result<()> {
    let ws = c.workspace()?;
    if c.read(|db| pending(db, ws, slug))?.is_some() {
        let _lease = lease(&c.k, ws, slug)?;
        recover(&c.k, ws, slug).await?;
    }
    Ok(())
}

pub(super) async fn restore(c: Ctx, i: RestoreIn) -> Result<Restored> {
    person(&c)?;
    let ws = c.workspace()?.to_string();
    if !history::valid_slug(&i.slug) {
        return Err(Error::not_found("app project", &i.slug));
    }
    let lease = lease(&c.k, &ws, &i.slug)?;
    recover(&c.k, &ws, &i.slug).await?;
    // It finishes or goes back even if the window that asked for it closes.
    tokio::spawn(async move {
        let _lease = lease;
        let copy = c.clone();
        let slug = i.slug.clone();
        let done = blocking(move || {
            let plan = prepare(&copy, &i)?;
            let label =
                if i.undo == Some(true) { "Undid project restore" } else { "Restored project version" };
            settle(&copy, &plan.ws, &plan.from, &plan.to, false)?;
            Ok(Restored { version: finish(&copy, &plan, label)?, previous: plan.previous })
        })
        .await;
        if done.is_err()
            && let Err(err) = recover(&c.k, &ws, &slug).await
        {
            tracing::warn!(error = ?err, "an unfinished app project restore is still to be undone");
        }
        done
    })
    .await?
}
