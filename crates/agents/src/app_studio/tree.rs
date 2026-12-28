//! Versions of a whole app project. A version names every file in the project's own folder by content
//! hash, so the bytes the file store already keeps are enough to put the project back.
use super::restore::{keep_identity, pending, recover_idle, restore, steps};
use super::{bound_chat, busy, history, is_busy, person, project_chat, stale};
use chausar_files::{
    Store, blocking,
    model::SnapshotEntry,
    paths::{RelPath, Roots, key_of},
    snapshot::SnapshotChangeKind,
};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Event, Kernel, Ms, NewEvent, Op, Result, Setup, Subscriber, Tx, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub(super) const MAX_FILES: usize = 500;
const PAGE: usize = 30;
/// How ids of versions of a whole project start. The dash keeps the access check for people, which
/// reads ids as `kind_hex`, from taking the end of one for an unknown record.
pub(super) const SAVED: &str = "studio_snap_tree-";
/// A checkpoint of the two managed files alone. It is never offered as a version of the project.
pub(super) const MANAGED: &str = "studio_snap_";
pub(super) const APP: &str = "app.json";
pub(super) const PROJECT: &str = "project.json";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AppStudioVersionsIn")]
struct ListIn {
    slug: String,
    /// Show the versions saved before this one.
    before: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AppStudioCaptureIn")]
struct CaptureIn {
    slug: String,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AppStudioCompareIn")]
struct CompareIn {
    slug: String,
    version: String,
}
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioProjectVersion")]
struct Version {
    id: String,
    label: String,
    files: u32,
    bytes: u64,
    by: String,
    created_at: Ms,
}
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioProjectVersions")]
struct Versions {
    /// Stands for every project file as it is now.
    current: String,
    /// The newest version holds the project as it is now.
    saved: bool,
    busy: bool,
    /// More files than a version of the whole project keeps.
    too_many: bool,
    items: Vec<Version>,
    older: bool,
}
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioCaptured")]
struct Captured {
    /// False when the newest version already held the project as it is.
    saved: bool,
}
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioFileRevision")]
struct Revision {
    id: String,
    version: u32,
    sha256: String,
    size: u64,
}
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioFileChange")]
struct Change {
    path: String,
    /// What happened to the file since the version was saved.
    change: SnapshotChangeKind,
    then: Option<Revision>,
    now: Option<Revision>,
}
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AppStudioCompared")]
struct Compared {
    current: String,
    /// The app blueprint in the saved version.
    app: Option<Revision>,
    changes: Vec<Change>,
    unchanged: u32,
}

pub(super) struct Held {
    pub entry: SnapshotEntry,
    pub version: u32,
    mtime: Ms,
}

pub(super) fn folder(slug: &str) -> String {
    format!("App Studio/{slug}")
}

/// Every live file in the project's folder: project.json, app.json, then the others by name.
pub(super) fn live(db: &Connection, ws: &str, slug: &str) -> Result<Vec<Held>> {
    let mut q = db.prepare_cached(
        "SELECT id,path,sha256,size,version,mtime FROM files
         WHERE workspace_id=?1 AND state='live' AND substr(key,1,length(?2))=?2
         ORDER BY CASE substr(key,length(?2)+1) WHEN 'project.json' THEN 0 WHEN 'app.json' THEN 1 ELSE 2 END, key",
    )?;
    let rows = q.query_map(params![ws, key_of(&format!("{}/", folder(slug)))], |r| {
        Ok(Held {
            entry: SnapshotEntry {
                file_id: r.get(0)?,
                path: r.get(1)?,
                sha256: r.get(2)?,
                size: r.get::<_, i64>(3)? as u64,
            },
            version: r.get(4)?,
            mtime: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn insert(
    db: &Connection,
    kind: &str,
    ws: &str,
    slug: &str,
    files: &[SnapshotEntry],
    label: &str,
    by: &str,
    at: Ms,
) -> Result<String> {
    let id = format!("{kind}{}", new_id("").trim_start_matches('_'));
    let bytes: u64 = files.iter().map(|file| file.size).sum();
    db.execute(
        "INSERT INTO file_snapshots(id,workspace_id,label,path,entries,files,bytes,by,created_at)
         VALUES(?,?,?,?,?,?,?,?,?)",
        params![
            id,
            ws,
            label,
            folder(slug),
            serde_json::to_string(files)?,
            files.len() as i64,
            i64::try_from(bytes).map_err(|_| history::bad_project())?,
            by,
            at
        ],
    )?;
    Ok(id)
}

/// `insert` for a version of the whole project, telling open screens.
pub(super) fn save(
    tx: &Tx,
    c: &Ctx,
    ws: &str,
    slug: &str,
    files: &[SnapshotEntry],
    label: &str,
) -> Result<String> {
    let id = insert(tx, SAVED, ws, slug, files, label, &c.actor.to_string(), tx.now)?;
    tx.emit(NewEvent::new(
        ws,
        "file_snapshots",
        "created",
        &id,
        json!({"path": folder(slug), "files": files.len()}),
    ))?;
    Ok(id)
}

pub(super) fn entries(files: &[Held]) -> Vec<SnapshotEntry> {
    files.iter().map(|held| held.entry.clone()).collect()
}

pub(super) fn mark(files: &[Held]) -> Result<String> {
    let all: Vec<_> =
        files.iter().map(|f| (&f.entry.path, &f.entry.file_id, f.version, &f.entry.sha256)).collect();
    Ok(history::digest(&serde_json::to_vec(&all)?))
}

pub(super) fn is_file(entry: &SnapshotEntry, slug: &str, name: &str) -> bool {
    key_of(&entry.path) == key_of(&format!("{}/{name}", folder(slug)))
}

/// Whether the disk still holds what the rows say, the same way the file store decides it.
pub(super) fn on_disk(roots: &Roots, files: &[Held]) -> Result<bool> {
    for file in files {
        let path = roots.resolve(&RelPath::parse(&file.entry.path)?)?.disk;
        let same = std::fs::symlink_metadata(&path).is_ok_and(|meta| {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |at| at.as_millis() as Ms);
            meta.is_file() && meta.len() == file.entry.size && mtime == file.mtime
        });
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The newest version of the whole project, saved no later than `until`.
pub(super) fn newest(db: &Connection, ws: &str, slug: &str, until: Ms) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT entries FROM file_snapshots
             WHERE workspace_id=? AND path=? AND id GLOB 'studio_snap_tree-*' AND created_at<=?
             ORDER BY created_at DESC, id DESC LIMIT 1",
            params![ws, folder(slug), until],
            |r| r.get(0),
        )
        .optional()?)
}

/// The files of one version of this project, and nothing outside its folder.
pub(super) fn saved(db: &Connection, ws: &str, slug: &str, id: &str) -> Result<Vec<SnapshotEntry>> {
    let missing = || Error::not_found("app version", id);
    let raw: String = db
        .query_row(
            "SELECT entries FROM file_snapshots
             WHERE id=? AND workspace_id=? AND path=? AND id GLOB 'studio_snap_tree-*'",
            params![id, ws, folder(slug)],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(missing)?;
    let files: Vec<SnapshotEntry> = serde_json::from_str(&raw)?;
    let root = RelPath::parse(&folder(slug))?;
    for file in &files {
        let path = RelPath::parse(&file.path)?;
        if path.key() == root.key() || !path.within(&root) {
            return Err(missing());
        }
    }
    Ok(files)
}

pub(super) struct Tree {
    pub ws: String,
    pub slug: String,
    pub conversation: String,
    pub files: Vec<Held>,
}

impl Tree {
    pub fn open(c: &Ctx, store: &Store, slug: &str) -> Result<Self> {
        if !history::valid_slug(slug) {
            return Err(Error::not_found("app project", slug));
        }
        let ws = c.workspace()?.to_string();
        store.reconcile(&ws, &RelPath::parse(&folder(slug))?)?;
        let metadata = store.find(&ws, None, Some(&format!("{}/{PROJECT}", folder(slug))))?;
        let conversation = history::project_conversation(store, &ws, slug, &metadata)?;
        let files = c.read(|db| {
            bound_chat(db, &ws, slug, &conversation)?;
            live(db, &ws, slug)
        })?;
        Ok(Self { ws, slug: slug.into(), conversation, files })
    }

    pub fn stale(&self) -> Error {
        stale(self.files.iter().find(|f| is_file(&f.entry, &self.slug, APP)).map_or(0, |f| f.version))
    }
}

pub(super) fn too_many() -> Error {
    Error::new(Code::NotAllowedNow, "This app project has too many files to keep as one version.")
        .recovery("Keep up to 500 files in the project folder.")
}

/// Save the project as it is, unless the newest version already holds exactly that.
fn capture(c: &Ctx, slug: &str, label: &str) -> Result<bool> {
    let store = Store::new(c.k.clone());
    let tree = Tree::open(c, &store, slug)?;
    c.write(|tx| {
        bound_chat(tx, &tree.ws, slug, &tree.conversation)?;
        // Half of a restore is not a version of anything.
        if pending(tx, &tree.ws, slug)?.is_some() {
            return Err(busy());
        }
        let files = entries(&live(tx, &tree.ws, slug)?);
        if files.len() > MAX_FILES {
            return Err(too_many());
        }
        if newest(tx, &tree.ws, slug, Ms::MAX)? == Some(serde_json::to_string(&files)?) {
            return Ok(false);
        }
        save(tx, c, &tree.ws, slug, &files, label)?;
        Ok(true)
    })
}

fn list(c: &Ctx, i: ListIn) -> Result<Versions> {
    let tree = Tree::open(c, &Store::new(c.k.clone()), &i.slug)?;
    let ws = &tree.ws;
    let now = serde_json::to_string(&entries(&tree.files))?;
    c.read(|db| {
        let busy = match project_chat(db, ws, &i.slug, &tree.conversation) {
            Err(err) if is_busy(&err) => true,
            chat => {
                chat?;
                pending(db, ws, &i.slug)?.is_some()
            }
        };
        // A checkpoint after one change and another before the next hold the same files: show one.
        let mut q = db.prepare_cached(
            "SELECT id,label,files,bytes,by,created_at FROM (
               SELECT *, lag(entries) OVER (ORDER BY created_at,id) AS prior FROM file_snapshots
               WHERE workspace_id=?1 AND path=?2 AND id GLOB 'studio_snap_tree-*')
             WHERE prior IS NOT entries AND (?3 IS NULL OR (created_at,id) <
               (SELECT created_at,id FROM file_snapshots WHERE id=?3 AND workspace_id=?1 AND path=?2))
             ORDER BY created_at DESC, id DESC LIMIT ?4",
        )?;
        let mut items: Vec<Version> = q
            .query_map(params![ws, folder(&i.slug), i.before, PAGE as i64 + 1], |r| {
                Ok(Version {
                    id: r.get(0)?,
                    label: r.get(1)?,
                    files: r.get(2)?,
                    bytes: r.get::<_, i64>(3)? as u64,
                    by: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let older = items.len() > PAGE;
        items.truncate(PAGE);
        Ok(Versions {
            current: mark(&tree.files)?,
            saved: newest(db, ws, &i.slug, Ms::MAX)? == Some(now),
            busy,
            too_many: tree.files.len() > MAX_FILES,
            items,
            older,
        })
    })
}

fn compare(c: &Ctx, i: CompareIn) -> Result<Compared> {
    let tree = Tree::open(c, &Store::new(c.k.clone()), &i.slug)?;
    c.read(|db| {
        let then = |e: &SnapshotEntry| -> Result<Revision> {
            let version: Option<u32> = db.query_row(
                "SELECT max(v.version) FROM file_versions v JOIN files f ON f.id=v.file_id
                 WHERE f.workspace_id=? AND f.id=? AND v.sha256=?",
                params![tree.ws, e.file_id, e.sha256],
                |r| r.get(0),
            )?;
            Ok(Revision {
                id: e.file_id.clone(),
                version: version.ok_or_else(|| Error::not_found("app version", &i.version))?,
                sha256: e.sha256.clone(),
                size: e.size,
            })
        };
        let target = saved(db, &tree.ws, &i.slug, &i.version)?;
        let app = target.iter().find(|e| is_file(e, &i.slug, APP)).map(&then).transpose()?;
        let versions: BTreeMap<&str, u32> =
            tree.files.iter().map(|f| (f.entry.file_id.as_str(), f.version)).collect();
        let from = entries(&tree.files);
        let to = keep_identity(&i.slug, &from, target);
        let mut changes = vec![];
        for (now, was) in steps(&from, &to) {
            let change = match (&now, &was) {
                (Some(_), None) => SnapshotChangeKind::Added,
                (None, _) => SnapshotChangeKind::Removed,
                _ => SnapshotChangeKind::Changed,
            };
            let Some(path) = now.as_ref().or(was.as_ref()).map(|e| e.path.clone()) else { continue };
            changes.push(Change {
                path,
                change,
                then: was.as_ref().map(&then).transpose()?,
                now: now.map(|e| Revision {
                    version: versions.get(e.file_id.as_str()).copied().unwrap_or_default(),
                    id: e.file_id,
                    sha256: e.sha256,
                    size: e.size,
                }),
            });
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        let same = to.len() - changes.iter().filter(|x| x.then.is_some()).count();
        Ok(Compared { current: mark(&tree.files)?, app, changes, unchanged: same as u32 })
    })
}

/// Saves the project before and after each request in its own chat.
struct AroundRequests;

#[async_trait::async_trait]
impl Subscriber for AroundRequests {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let before = e.kind == "created";
        let ended = e.kind == "state"
            && matches!(
                e.data["to"].as_str(),
                Some("done" | "blocked" | "failed" | "stopped" | "over_budget" | "waiting")
            );
        let Some(ws) = e.workspace_id.clone().filter(|_| before || ended) else { return Ok(()) };
        // A question asked by `app_studio.change` changes no file, and that change saves its own versions.
        // After a restart a request may be over before its start is heard: that is not "before" any more.
        let about: Option<String> = k.db().read(|db| {
            Ok(db
                .query_row(
                    "SELECT c.about FROM runs r JOIN conversations c ON c.id=r.conversation_id
                     WHERE r.id=?1 AND r.workspace_id=?2 AND c.workspace_id=?2 AND r.kind<>'ask'
                       AND c.about IS NOT NULL AND (?3=0 OR r.state IN ('queued','working'))",
                    params![e.entity_id, ws, before],
                    |r| r.get(0),
                )
                .optional()?)
        })?;
        let about: Option<crate::types::About> = about.and_then(|raw| serde_json::from_str(&raw).ok());
        let Some(about) = about.filter(|a| a.kind == "app_studio") else { return Ok(()) };
        let c = k.ctx(Actor::system("app_studio"), Some(&ws));
        let label = if before { "Before project request" } else { "After project request" };
        match blocking(move || capture(&c, &about.id, label)).await {
            // A restore is moving files. The event comes again in a moment.
            Err(err) if is_busy(&err) => Err(err),
            Err(err) => {
                tracing::warn!(error = ?err, "could not save a version of an app project");
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }
}

pub(super) fn register(setup: &mut Setup) {
    setup.subscribe("agents.app_studio", &["runs"], AroundRequests);
    setup.ops.add(
        Op::read("app_studio.versions", "List project versions")
            .ui_only()
            .for_team()
            .describe("Saved versions of every file in a local app project, newest first."),
        |c: Ctx, i: ListIn| async move {
            if let Err(err) = recover_idle(&c, &i.slug).await {
                tracing::warn!(error = ?err, "an unfinished app project restore is still to be undone");
            }
            blocking(move || list(&c, i)).await
        },
    );
    setup.ops.add(
        Op::read("app_studio.compare", "Compare a project version")
            .ui_only()
            .for_team()
            .describe("What restoring a saved version would change in a local app project. Changes nothing."),
        |c: Ctx, i: CompareIn| async move { blocking(move || compare(&c, i)).await },
    );
    setup.ops.add(
        Op::write("app_studio.capture", "Save a project version")
            .ui_only()
            .for_team()
            .timeout(300)
            .describe("Save every file in a local app project as one version."),
        |c: Ctx, i: CaptureIn| async move {
            person(&c)?;
            recover_idle(&c, &i.slug).await?;
            let saved = blocking(move || capture(&c, &i.slug, "Saved project version")).await?;
            Ok(Captured { saved })
        },
    );
    setup.ops.add(
        Op::write("app_studio.restore", "Restore a project version")
            .ui_only()
            .for_team()
            .timeout(600)
            .describe("Put the files of a local app project back to a saved version, as a new version."),
        restore,
    );
}
