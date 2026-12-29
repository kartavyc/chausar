//! Workflows and their versions. A version is never changed once anything has used it.

use crate::def::Definition;
use crate::engine::store;
use crate::hands::{self, Hands};
use crate::machines::{WorkflowEvent, WorkflowMachine, WorkflowState};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{Error, MINUTE, Ms, Result, Tx, db, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Workflow {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub description: String,
    pub folder: Option<String>,
    pub state: WorkflowState,
    /// The newest version, which is what the editor shows.
    pub version: u32,
    /// The version that runs. Empty until it is published.
    pub live_version: Option<u32>,
    /// Goes up with every change. Send it back when saving, so two people cannot overwrite each other.
    pub revision: u32,
    /// Who made it: `owner`, `agent:...` or `playbook:...`.
    pub origin: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowVersion")]
pub struct Version {
    pub workflow_id: String,
    pub version: u32,
    /// Its content as a fingerprint. Send it back when publishing.
    pub hash: String,
    pub note: Option<String>,
    pub by: String,
    pub live: bool,
    /// Who else wrote, changed or fed it. Empty when all of it is the owner's.
    #[serde(default = "crate::hands::unknown")]
    pub hands: Hands,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &Row) -> rusqlite::Result<Workflow> {
    Ok(Workflow {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        title: r.get("title")?,
        description: r.get("description")?,
        folder: r.get("folder")?,
        state: db::enum_col(r, "state")?,
        version: r.get("version")?,
        live_version: r.get("live_version")?,
        revision: r.get("revision")?,
        origin: r.get("origin")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get_row(c: &Connection, id: &str) -> Result<Workflow> {
    c.query_row("SELECT * FROM workflows WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("workflow", id))
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Workflow> {
    let w = get_row(c, id)?;
    if w.workspace_id == ws { Ok(w) } else { Err(Error::not_found("workflow", id)) }
}
pub fn list(c: &Connection, ws: &str, archived: bool) -> Result<Vec<Workflow>> {
    let mut q = c.prepare_cached("SELECT * FROM workflows WHERE workspace_id=? AND (?2 OR state<>'archived') ORDER BY title COLLATE NOCASE")?;
    Ok(q.query_map(params![ws, archived], load)?.collect::<rusqlite::Result<_>>()?)
}
pub fn hash_of(c: &Connection, id: &str, version: u32) -> Result<String> {
    c.query_row(
        "SELECT hash FROM workflow_versions WHERE workflow_id=? AND version=?",
        params![id, version],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::not_found("version", &version.to_string()))
}
/// Everyone but the owner who wrote that version.
pub fn hands_of(c: &Connection, id: &str, version: u32) -> Result<Hands> {
    let stored: Option<Option<String>> = c
        .query_row(
            "SELECT hands FROM workflow_versions WHERE workflow_id=? AND version=?",
            params![id, version],
            |r| r.get(0),
        )
        .optional()?;
    stored.map(hands::read).ok_or_else(|| Error::not_found("version", &version.to_string()))
}
pub fn definition(c: &Connection, id: &str, version: u32) -> Result<Definition> {
    store::definition(c, &hash_of(c, id, version)?)
}

// Only the editor history is bounded. Runs, published workflows and exports can
// still resolve their exact versions. Count rows, even if version numbers skip.
const HISTORY_LIMIT: u32 = 50;

fn history_start(c: &Connection, w: &Workflow) -> Result<u32> {
    Ok(c.query_row(
        "SELECT version FROM workflow_versions WHERE workflow_id=?1 AND version<=?2
         ORDER BY version DESC LIMIT 1 OFFSET ?3",
        params![w.id, w.version, HISTORY_LIMIT - 1],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or(1))
}

pub fn versions(c: &Connection, w: &Workflow, before: Option<u32>) -> Result<Vec<Version>> {
    // A cursor can narrow the latest 50, never move the window back.
    let first = history_start(c, w)?;
    let last = before.map_or(w.version, |n| w.version.min(n.saturating_sub(1)));
    let mut q = c.prepare_cached(
        "SELECT * FROM workflow_versions WHERE workflow_id=?1 AND version BETWEEN ?2 AND ?3
         ORDER BY version DESC",
    )?;
    let rows = q.query_map(params![w.id, first, last], |r| {
        let version = r.get("version")?;
        Ok(Version {
            workflow_id: r.get("workflow_id")?,
            version,
            hash: r.get("hash")?,
            note: r.get("note")?,
            by: r.get("by")?,
            live: w.live_version == Some(version),
            hands: hands::read(r.get("hands")?),
            created_at: r.get("created_at")?,
            updated_at: r.get("updated_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn version_author(c: &Connection, id: &str, version: u32) -> Result<String> {
    Ok(c.query_row(
        "SELECT by FROM workflow_versions WHERE workflow_id=?1 AND version=?2",
        params![id, version],
        |r| r.get(0),
    )?)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowSave {
    /// Leave out to create one.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Empty text takes it out of its folder.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub definition: Option<Definition>,
    /// What changed, for the version list. Starts a version of its own.
    #[serde(default)]
    pub note: Option<String>,
    /// The revision you started from. Saving is refused if someone changed it since.
    #[serde(default)]
    pub revision: Option<u32>,
    /// Where it came from, such as `playbook:...`. Only the owner and Chausar itself can say so.
    #[serde(default)]
    pub origin: Option<String>,
}

pub(crate) fn check_revision(w: &Workflow, revision: Option<u32>) -> Result<()> {
    if revision.is_some_and(|r| r != w.revision) {
        return Err(Error::conflict(format!("\"{}\" was changed somewhere else in the meantime.", w.title))
            .recovery("Open the latest version and make your change again.")
            .data(serde_json::json!({"revision": w.revision})));
    }
    Ok(())
}

/// Edits that follow each other closely end up in one version, unless it was published, used or
/// given a note.
const SAME_SITTING: Ms = 15 * MINUTE;

/// `by` is the caller, nobody when that is the owner. `from` is who wrote the definition when it was
/// not typed here: an earlier version, a file. Without it the owner's save makes it the owner's.
pub fn save(tx: &Tx, ws: &str, i: WorkflowSave, by: Hands, from: Option<Hands>) -> Result<Workflow> {
    save_draft(tx, ws, i, by, from, false)
}

fn save_draft(
    tx: &Tx,
    ws: &str,
    i: WorkflowSave,
    by: Hands,
    from: Option<Hands>,
    restoring: bool,
) -> Result<Workflow> {
    if i.title.as_ref().is_some_and(|t| t.trim().is_empty()) {
        return Err(Error::invalid("Give the workflow a name."));
    }
    let note = i.note.as_ref().map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    let package = hands::package(i.origin.as_deref());
    let Some(id) = i.id else {
        // The review dialog reuses this origin on retry. Bind creation to one
        // workspace and refuse both exact retries and changed payloads.
        if let Some(origin) = i.origin.as_deref().filter(|o| o.starts_with("browser-lesson:")) {
            let plain = serde_json::to_string(&i.definition)?;
            if tx.actor() != "owner"
                || origin.len() > 96
                || origin == "browser-lesson:"
                || [&plain, i.title.as_deref().unwrap_or(""), i.description.as_deref().unwrap_or("")]
                    .into_iter()
                    .any(|v| crate::expr::is_template(v) || v.contains("{#"))
            {
                return Err(Error::invalid("Use plain instructions for a browser lesson."));
            }
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflows WHERE workspace_id=? AND origin=?)",
                params![ws, origin],
                |r| r.get(0),
            )?;
            if exists {
                return Err(Error::conflict("This lesson already has a workflow. Open it in Workflows."));
            }
        }
        let id = new_id("wfl");
        let hash = store::keep(tx, &i.definition.unwrap_or_default())?;
        tx.execute(
            "INSERT INTO workflows(id,workspace_id,title,description,folder,state,version,live_version,revision,origin,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,'draft',1,NULL,1,?6,?7,?7)",
            params![id, ws, i.title.as_deref().unwrap_or("New workflow").trim(), i.description.unwrap_or_default(), tidy(i.folder), crate::hands::origin(tx, i.origin), tx.now],
        )?;
        let mut hands = from.unwrap_or_default();
        hands::join(&mut hands, package);
        hands::join(&mut hands, by);
        add_version(tx, &id, 1, &hash, note, &hands)?;
        tx.emit(NewEvent::new(ws, "workflows", "created", &id, serde_json::json!({})))?;
        return get_row(tx, &id);
    };
    let w = get(tx, ws, &id)?;
    check_revision(&w, i.revision)?;
    if w.state == WorkflowState::Archived {
        return Err(Error::conflict(format!("\"{}\" is archived.", w.title)).recovery("Bring it back first."));
    }
    let mut version = w.version;
    if let Some(def) = &i.definition {
        let hash = store::keep(tx, def)?;
        if restoring || hash != hash_of(tx, &id, w.version)? {
            let mut hands = match from {
                Some(h) => h,
                // The owner's own change is theirs; what a package wrote around it stays the package's.
                None if by.is_empty() => hands::packages(&hands_of(tx, &id, w.version)?),
                None => hands_of(tx, &id, w.version)?,
            };
            hands::join(&mut hands, package);
            hands::join(&mut hands, by);
            let same: bool = !restoring
                && note.is_none()
                && w.live_version != Some(w.version)
                && tx.query_row(
                    "SELECT by=?3 AND note IS NULL AND updated_at>?4 AND NOT EXISTS(SELECT 1 FROM workflow_runs r WHERE r.workflow_id=?1 AND r.version=?2) FROM workflow_versions WHERE workflow_id=?1 AND version=?2",
                    params![id, w.version, tx.actor(), tx.now - SAME_SITTING],
                    |r| r.get(0),
                )?
                && !asked_for(tx, ws, &id)?;
            if same {
                tx.execute(
                    "UPDATE workflow_versions SET hash=?, hands=?, updated_at=? WHERE workflow_id=? AND version=?",
                    params![hash, serde_json::to_string(&hands)?, tx.now, id, w.version],
                )?;
            } else {
                version += 1;
                add_version(tx, &id, version, &hash, note, &hands)?;
            }
        }
    }
    let folder = match i.folder {
        Some(f) => tidy(Some(f)),
        None => w.folder,
    };
    tx.execute(
        "UPDATE workflows SET title=?, description=?, folder=?, version=?, revision=revision+1, updated_at=? WHERE id=?",
        params![i.title.as_deref().map_or(w.title.as_str(), str::trim), i.description.unwrap_or(w.description), folder, version, tx.now, id],
    )?;
    tx.emit(NewEvent::new(ws, "workflows", "updated", &id, serde_json::json!({"version": version})))?;
    get_row(tx, &id)
}
/// Whether the owner is being asked to publish it, or has just agreed. The version they were shown
/// stays as it is.
fn asked_for(c: &Connection, ws: &str, id: &str) -> Result<bool> {
    let open = [ApprovalState::Pending, ApprovalState::Approved];
    for state in open {
        let all = approval::list(c, Some(ws), Some(state))?;
        if all.iter().any(|a| a.tool == "workflows.publish" && a.input["id"] == id) {
            return Ok(true);
        }
    }
    Ok(false)
}
fn tidy(folder: Option<String>) -> Option<String> {
    folder.map(|f| f.trim().to_string()).filter(|f| !f.is_empty())
}
fn add_version(
    tx: &Tx,
    id: &str,
    version: u32,
    hash: &str,
    note: Option<String>,
    hands: &Hands,
) -> Result<()> {
    tx.execute(
        "INSERT INTO workflow_versions(workflow_id,version,hash,note,by,created_at,updated_at,hands) VALUES(?1,?2,?3,?4,?5,?6,?6,?7)",
        params![id, version, hash, note, tx.actor(), tx.now, serde_json::to_string(hands)?],
    )?;
    Ok(())
}
/// Put an old version back as a new one, so nothing in between is lost.
pub fn restore(tx: &Tx, ws: &str, id: &str, version: u32, by: Hands) -> Result<Workflow> {
    restore_reviewed(tx, ws, id, version, None, None, by)
}

/// Check both sides of a restore in the same write transaction as the draft save.
pub(crate) fn restore_reviewed(
    tx: &Tx,
    ws: &str,
    id: &str,
    version: u32,
    revision: Option<u32>,
    hash: Option<&str>,
    by: Hands,
) -> Result<Workflow> {
    let w = get(tx, ws, id)?;
    if version < history_start(tx, &w)? {
        return Err(Error::conflict("Choose one of the latest 50 workflow versions to restore.")
            .data(serde_json::json!({"revision": w.revision})));
    }
    if let Some(expected) = hash
        && hash_of(tx, id, version)? != expected
    {
        return Err(Error::conflict("The selected workflow version has changed. Review it again.")
            .data(serde_json::json!({"revision": w.revision})));
    }
    let def = definition(tx, id, version)?;
    let from = hands_of(tx, id, version)?;
    save_draft(
        tx,
        ws,
        WorkflowSave {
            id: Some(w.id),
            definition: Some(def),
            revision,
            note: Some(format!("Back to version {version}")),
            ..Default::default()
        },
        by,
        Some(from),
        true,
    )
}

/// Make a version the one that runs. The caller has checked it. With `agreed` the owner has seen it
/// and it is theirs from now on.
/// `agreed`: the owner publishes it or said yes to that. `read`: they did so on its own screen, so
/// even what a package wrote is theirs now.
pub fn publish(tx: &Tx, w: &Workflow, version: u32, agreed: bool, read: bool) -> Result<Workflow> {
    if agreed {
        let left = hands::after_yes(&hands_of(tx, &w.id, version)?, read);
        tx.execute(
            "UPDATE workflow_versions SET hands=? WHERE workflow_id=? AND version=?",
            params![serde_json::to_string(&left)?, w.id, version],
        )?;
    }
    let plan = store::plan(tx, &hash_of(tx, &w.id, version)?)?;
    tx.execute(
        "UPDATE workflows SET live_version=?, revision=revision+1 WHERE id=?",
        params![version, w.id],
    )?;
    tx.advance::<WorkflowMachine>(&w.id, WorkflowEvent::Publish, Some(&format!("version {version}")))?;
    crate::trigger::install(tx, w, &plan)?;
    get_row(tx, &w.id)
}
/// A clock move changes just the live definition. Keep the authority of both
/// versions and leave any unpublished work at the top of its version history.
pub(crate) fn move_schedule_version(tx: &Tx, w: &Workflow, def: &Definition) -> Result<()> {
    let live = w.live_version.ok_or_else(|| Error::internal("missing live workflow version"))?;
    let next = w.version + 1;
    let hash = store::keep(tx, def)?;
    let hands = hands_of(tx, &w.id, live)?;
    add_version(tx, &w.id, next, &hash, None, &hands)?;
    let newest = if w.version == live {
        next
    } else {
        tx.execute(
            "INSERT INTO workflow_versions(workflow_id,version,hash,note,by,created_at,updated_at,hands)
             SELECT workflow_id,?3,hash,note,by,created_at,updated_at,hands FROM workflow_versions
             WHERE workflow_id=?1 AND version=?2",
            params![w.id, w.version, next + 1],
        )?;
        next + 1
    };
    tx.execute(
        "UPDATE workflows SET version=?, live_version=?, revision=revision+1, updated_at=? WHERE id=?",
        params![newest, next, tx.now, w.id],
    )?;
    tx.emit(NewEvent::new(
        &w.workspace_id,
        "workflows",
        "updated",
        &w.id,
        serde_json::json!({"version": newest}),
    ))?;
    Ok(())
}
/// Runs already going finish; nothing new starts.
pub fn pause(tx: &Tx, w: &Workflow, how: WorkflowEvent) -> Result<Workflow> {
    tx.advance::<WorkflowMachine>(&w.id, how, None)?;
    crate::trigger::switch_off(tx, &w.id)?;
    tx.execute("UPDATE workflows SET revision=revision+1 WHERE id=?", [&w.id])?;
    get_row(tx, &w.id)
}
