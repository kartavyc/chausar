//! Editable documents (image edits, designs, videos, campaigns, walkthroughs) with full version
//! history and review. People and agents edit the same document: whole saves check the version,
//! patches apply to the latest version, and every change is an event screens follow.

use crate::assets;
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Actor, ById, Code, Ctx, Error, Ms, NewEvent, Op, Result, Setup, Tx, json_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// Review of a piece of work, from draft to approved.
    ProjectMachine: "content_project" on "content_projects";
    states ProjectState {
        Draft = "draft" ("Being made."),
        InReview = "in_review" ("Waiting for review."),
        ChangesRequested = "changes_requested" ("The reviewer asked for changes."),
        Approved = "approved" ("Approved for use. Editing it sends it back to draft."),
        Archived = "archived" ("Put away."),
    }
    events ProjectEvent { Submit = "submit", Approve = "approve", RequestChanges = "request_changes", Withdraw = "withdraw", Reopen = "reopen", Archive = "archive", Restore = "restore" }
    // The owner may approve their own draft directly; only the owner can approve at all.
    Draft: Submit => InReview, Approve => Approved, Archive => Archived;
    InReview: Approve => Approved, RequestChanges => ChangesRequested, Withdraw => Draft;
    ChangesRequested: Submit => InReview, Approve => Approved, Archive => Archived;
    Approved: Reopen => Draft, Archive => Archived;
    Archived: Restore => Draft;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectKind {
    /// A photo with a list of edits.
    Image,
    /// A layout of pictures, text, shapes and logos on a canvas.
    Design,
    /// A timeline of clips, text, captions and sound.
    Video,
    /// A brief, plan, deliverables, calendar and review.
    Campaign,
    /// A property tour made from approved photos and panoramas.
    Walkthrough,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ContentProject")]
pub struct Project {
    pub id: String,
    pub kind: ProjectKind,
    pub title: String,
    pub body: Value,
    pub version: i64,
    pub state: ProjectState,
    pub brand_id: Option<String>,
    /// The campaign it belongs to, or the project it is a variation of.
    pub parent_id: Option<String>,
    /// Who last changed it.
    pub by: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get("id")?,
        kind: chausar_kernel::enum_col(r, "kind")?,
        title: r.get("title")?,
        body: json_col(r, "body")?,
        version: r.get("version")?,
        state: chausar_kernel::enum_col(r, "state")?,
        brand_id: r.get("brand_id")?,
        parent_id: r.get("parent_id")?,
        by: r.get("by")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Project> {
    c.query_row("SELECT * FROM content_projects WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("project", id))
}
pub fn at_version(c: &rusqlite::Connection, ws: &str, id: &str, version: i64) -> Result<Project> {
    let mut p = get(c, ws, id)?;
    if p.version != version {
        let (title, body): (String, String) = c
            .query_row(
                "SELECT title, body FROM content_project_versions WHERE project_id=? AND version=?",
                params![id, version],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| Error::not_found("version", &format!("{id}@{version}")))?;
        p.title = title;
        p.body = serde_json::from_str(&body)?;
        p.version = version;
    }
    Ok(p)
}

/// Check a body against its kind's schema so a bad edit fails at save, not at render.
pub fn validate(kind: ProjectKind, body: &Value) -> Result<()> {
    let check = |r: Result<()>| {
        r.map_err(|e| {
            Error::invalid(format!("That {} is not valid: {}", kind_label(kind), e.message))
                .recovery(e.recovery.unwrap_or_default())
        })
    };
    match kind {
        ProjectKind::Image | ProjectKind::Design => check(crate::image::Doc::parse(body).map(|_| ())),
        ProjectKind::Video => check(crate::video::timeline::Timeline::parse(body).and_then(|t| t.check())),
        ProjectKind::Campaign => check(crate::campaign::Campaign::parse(body).map(|_| ())),
        ProjectKind::Walkthrough => check(crate::walkthrough::Walkthrough::parse(body).map(|_| ())),
    }
}
pub fn kind_label(k: ProjectKind) -> &'static str {
    match k {
        ProjectKind::Image => "image edit",
        ProjectKind::Design => "design",
        ProjectKind::Video => "video",
        ProjectKind::Campaign => "campaign",
        ProjectKind::Walkthrough => "walkthrough",
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ProjectSave {
    /// Leave out to create a new project.
    pub id: Option<String>,
    /// Needed when creating.
    pub kind: Option<ProjectKind>,
    pub title: Option<String>,
    pub body: Value,
    /// The version you edited. If someone saved since, this is a conflict; use `content.project_patch` to merge small changes.
    pub version: Option<i64>,
    pub brand_id: Option<String>,
    pub parent_id: Option<String>,
    /// What changed, for the history.
    pub note: Option<String>,
}

/// One change at a JSON pointer, such as `/tracks/0/clips/2/speed`.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Patch {
    /// Set a value, creating the key or replacing what is there. `-` appends to a list.
    Set {
        path: String,
        value: Value,
    },
    /// Insert into a list at an index, shifting the rest.
    Insert {
        path: String,
        value: Value,
    },
    Remove {
        path: String,
    },
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ProjectPatch {
    pub id: String,
    pub patches: Vec<Patch>,
    pub note: Option<String>,
}

pub fn save(tx: &Tx, ws: &str, i: ProjectSave) -> Result<Project> {
    let id = match &i.id {
        Some(id) => {
            let old = get(tx, ws, id)?;
            if i.version.is_some_and(|v| v != old.version) {
                return Err(Error::conflict(format!(
                    "{} saved a newer version of this while you were editing.",
                    who(&old.by)
                ))
                .recovery("Reload to see their change, then make yours again, or send it as a patch.")
                .data(json!({"version": old.version, "by": old.by})));
            }
            validate(old.kind, &i.body)?;
            write_version(tx, ws, &old, i.title.as_deref(), &i.body, i.note.as_deref())?;
            if let Some(b) = &i.brand_id {
                tx.execute("UPDATE content_projects SET brand_id=? WHERE id=?", params![b, id])?;
            }
            id.clone()
        }
        None => return create(tx, ws, new_id("prj"), i),
    };
    get(tx, ws, &id)
}

/// A group of designs can reserve its child IDs before saving the parent in this transaction.
/// The ID is always generated here in the engine, never read from a document.
pub(super) fn create(tx: &Tx, ws: &str, id: String, i: ProjectSave) -> Result<Project> {
    let kind = i.kind.ok_or_else(|| Error::invalid("Say what kind of project this is."))?;
    validate(kind, &i.body)?;
    let title = i.title.clone().unwrap_or_else(|| format!("Untitled {}", kind_label(kind)));
    let body = i.body.to_string();
    tx.execute(
                "INSERT INTO content_projects(id,workspace_id,kind,title,body,version,state,brand_id,parent_id,by,created_at,updated_at) VALUES(?,?,?,?,?,1,'draft',?,?,?,?,?)",
                params![id, ws, chausar_kernel::enum_str(&kind)?, title, body, i.brand_id, i.parent_id, tx.actor(), tx.now, tx.now],
            )?;
    tx.execute(
                "INSERT INTO content_project_versions(project_id,version,title,body,note,by,at) VALUES(?,1,?,?,?,?,?)",
                params![id, title, body, i.note.as_deref().unwrap_or("Created"), tx.actor(), tx.now],
            )?;
    assets::record_usage(tx, ws, &id, &i.body)?;
    tx.emit(NewEvent::new(
        ws,
        "content",
        "project_saved",
        &id,
        json!({"version": 1, "kind": kind, "by": tx.actor()}),
    ))?;
    get(tx, ws, &id)
}

fn who(actor: &str) -> String {
    match actor {
        "owner" => "You".into(),
        a if a.starts_with("agent:") => "An agent".into(),
        _ => "Someone".into(),
    }
}

fn write_version(
    tx: &Tx,
    ws: &str,
    old: &Project,
    title: Option<&str>,
    body: &Value,
    note: Option<&str>,
) -> Result<()> {
    let version = old.version + 1;
    let title = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&old.title).to_string();
    let text = body.to_string();
    tx.execute(
        "UPDATE content_projects SET title=?, body=?, version=?, by=?, updated_at=? WHERE id=?",
        params![title, text, version, tx.actor(), tx.now, old.id],
    )?;
    tx.execute(
        "INSERT INTO content_project_versions(project_id,version,title,body,note,by,at) VALUES(?,?,?,?,?,?,?)",
        params![old.id, version, title, text, note, tx.actor(), tx.now],
    )?;
    // Approval covers what was approved; a change needs a fresh look.
    if old.state == ProjectState::Approved {
        tx.advance::<ProjectMachine>(&old.id, ProjectEvent::Reopen, Some("edited after approval"))?;
    }
    assets::record_usage(tx, ws, &old.id, body)?;
    tx.emit(NewEvent::new(
        ws,
        "content",
        "project_saved",
        &old.id,
        json!({"version": version, "kind": old.kind, "by": tx.actor(), "note": note}),
    ))?;
    Ok(())
}

fn pointer_parts(path: &str) -> Result<Vec<String>> {
    if !path.starts_with('/') {
        return Err(Error::invalid(format!("\"{path}\" is not a path. Start it with /.")));
    }
    Ok(path[1..].split('/').map(|p| p.replace("~1", "/").replace("~0", "~")).collect())
}
pub fn apply(body: &mut Value, p: &Patch) -> Result<()> {
    let (path, value) = match p {
        Patch::Set { path, value } | Patch::Insert { path, value } => (path, Some(value)),
        Patch::Remove { path } => (path, None),
    };
    let mut parts = pointer_parts(path)?;
    let last = parts.pop().ok_or_else(|| Error::invalid("Say which part to change."))?;
    let mut cur = &mut *body;
    for part in &parts {
        cur = match cur {
            Value::Object(m) => m.get_mut(part),
            Value::Array(a) => part.parse::<usize>().ok().and_then(|i| a.get_mut(i)),
            _ => None,
        }
        .ok_or_else(|| {
            Error::new(Code::Conflict, format!("{path} no longer exists."))
                .recovery("Reload the project and try again.")
        })?;
    }
    let missing = || {
        Error::new(Code::Conflict, format!("{path} no longer exists."))
            .recovery("Reload the project and try again.")
    };
    match (cur, p) {
        (Value::Object(m), Patch::Remove { .. }) => {
            m.remove(&last).ok_or_else(missing)?;
        }
        (Value::Object(m), _) => {
            m.insert(last, value.cloned().unwrap_or(Value::Null));
        }
        (Value::Array(a), Patch::Remove { .. }) => {
            let i: usize = last.parse().map_err(|_| missing())?;
            if i >= a.len() {
                return Err(missing());
            }
            a.remove(i);
        }
        (Value::Array(a), Patch::Insert { value, .. }) => {
            let i = if last == "-" { a.len() } else { last.parse().map_err(|_| missing())? };
            if i > a.len() {
                return Err(missing());
            }
            a.insert(i, value.clone());
        }
        (Value::Array(a), Patch::Set { value, .. }) => {
            if last == "-" {
                a.push(value.clone());
            } else {
                let i: usize = last.parse().map_err(|_| missing())?;
                *a.get_mut(i).ok_or_else(missing)? = value.clone();
            }
        }
        _ => return Err(missing()),
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct ProjectsQuery {
    pub kind: Option<ProjectKind>,
    pub state: Option<ProjectState>,
    pub parent_id: Option<String>,
    pub include_archived: bool,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSummary {
    pub id: String,
    pub kind: ProjectKind,
    pub title: String,
    pub version: i64,
    pub state: ProjectState,
    pub parent_id: Option<String>,
    pub by: String,
    pub updated_at: Ms,
    /// Latest finished render, for a preview.
    pub preview_asset_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VersionInfo {
    pub version: i64,
    pub title: String,
    pub note: Option<String>,
    pub by: String,
    pub at: Ms,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ProjectAt {
    pub id: String,
    pub version: Option<i64>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ProjectRestore {
    pub id: String,
    /// The historical version to bring back as a new one.
    pub version: i64,
    /// The current version on screen when the person chose to restore.
    pub expected_version: Option<i64>,
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewAction {
    Submit,
    Approve,
    RequestChanges,
    Withdraw,
    Archive,
    Restore,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Review {
    pub id: String,
    pub action: ReviewAction,
    /// Bind this decision to the exact document and review state on screen.
    pub expected_version: Option<i64>,
    pub expected_state: Option<ProjectState>,
    /// When reviewing from a campaign, require that exact finished proof.
    pub expected_render_id: Option<String>,
    /// When reviewing a single attached result, bind the file to its exact finished render.
    pub expected_asset_id: Option<String>,
    /// What should change, or why it is approved.
    pub note: Option<String>,
}

impl Project {
    pub(super) fn expect_version(&self, expected: Option<i64>) -> Result<()> {
        if expected.is_some_and(|v| v != self.version) {
            return Err(Error::conflict("The project changed. Review the latest version first."));
        }
        Ok(())
    }
}

pub fn review(tx: &Tx, ws: &str, actor: &Actor, i: &Review) -> Result<Project> {
    let project = get(tx, ws, &i.id)?;
    if matches!(i.action, ReviewAction::Approve) && *actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only you can approve work for use.")
            .recovery("Submit it for review; the owner approves it."));
    }
    project.expect_version(i.expected_version)?;
    if i.expected_state.is_some_and(|s| s != project.state) {
        return Err(Error::conflict("The project changed. Review the latest version first."));
    }
    if let Some(id) = &i.expected_asset_id {
        let changed = || Error::conflict("The project changed. Review the latest version first.");
        let asset = assets::get(tx, ws, id)?;
        let render_id = asset.provenance.render_id.as_ref().ok_or_else(changed)?;
        let r = crate::renders::get(tx, ws, render_id)?;
        if i.expected_version.is_none()
            || i.expected_state.is_none()
            || asset.state != assets::AssetState::Active
            || asset.provenance.project_id.as_ref() != Some(&project.id)
            || r.project_id != project.id
            || r.project_version != project.version
            || r.asset_id.as_ref() != Some(id)
            || r.state != crate::renders::RenderState::Done
            || i.expected_render_id.as_ref().is_some_and(|expected| expected != render_id)
        {
            return Err(changed());
        }
        // A second export may have replaced this file without a document edit.
        let latest: String = tx.query_row(
            "SELECT id FROM content_renders WHERE workspace_id=? AND project_id=? AND project_version=?
             AND format=? AND preset IS ? AND variant IS ? ORDER BY created_at DESC, rowid DESC LIMIT 1",
            params![
                ws,
                project.id,
                project.version,
                chausar_kernel::enum_str(&r.format)?,
                r.preset,
                r.variant
            ],
            |row| row.get(0),
        )?;
        if latest != *render_id {
            return Err(changed());
        }
    }
    if let Some(id) = &i.expected_render_id {
        let render = crate::renders::get(tx, ws, id)?;
        let Some(preset) = render.preset else {
            return Err(Error::conflict("The project changed. Review the latest version first."));
        };
        let latest = crate::campaign::proof(tx, ws, &project, &preset)?;
        if latest.render.as_ref().is_none_or(|r| {
            r.id != *id || r.state != crate::renders::RenderState::Done || r.asset_id.is_none()
        }) {
            return Err(Error::conflict("The project changed. Review the latest version first."));
        }
    }
    if matches!(i.action, ReviewAction::Approve) {
        crate::carousel::review::approve(tx, ws, &project, i)?;
    }
    let ev = match i.action {
        ReviewAction::Submit => ProjectEvent::Submit,
        ReviewAction::Approve => ProjectEvent::Approve,
        ReviewAction::RequestChanges => ProjectEvent::RequestChanges,
        ReviewAction::Withdraw => ProjectEvent::Withdraw,
        ReviewAction::Archive => ProjectEvent::Archive,
        ReviewAction::Restore => ProjectEvent::Restore,
    };
    tx.advance::<ProjectMachine>(&i.id, ev, i.note.as_deref())?;
    get(tx, ws, &i.id)
}

pub fn register(s: &mut Setup) {
    s.machine::<ProjectMachine>();
    let o = &mut s.ops;
    o.add(
        Op::read("content.projects", "List content projects").describe("Image edits, designs, videos, campaigns and walkthroughs, most recently changed first."),
        |c: Ctx, q: ProjectsQuery| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut st = db.prepare_cached(
                    "SELECT p.id,p.kind,p.title,p.version,p.state,p.parent_id,p.by,p.updated_at,
                       (SELECT r.asset_id FROM content_renders r WHERE r.project_id=p.id AND r.state='done' ORDER BY r.updated_at DESC LIMIT 1)
                     FROM content_projects p WHERE p.workspace_id=?1 AND (?2 IS NULL OR p.kind=?2) AND (?3 IS NULL OR p.state=?3)
                       AND (?4 IS NULL OR p.parent_id=?4) AND (?5 OR p.state<>'archived') ORDER BY p.updated_at DESC LIMIT ?6",
                )?;
                let kind = q.kind.map(|k| chausar_kernel::enum_str(&k)).transpose()?;
                let rows = st.query_map(
                    params![ws, kind, q.state.map(|s| s.as_str()), q.parent_id, q.include_archived, q.limit.unwrap_or(100).min(500)],
                    |r| {
                        Ok(ProjectSummary {
                            id: r.get(0)?,
                            kind: chausar_kernel::enum_col(r, "kind")?,
                            title: r.get(2)?,
                            version: r.get(3)?,
                            state: chausar_kernel::enum_col(r, "state")?,
                            parent_id: r.get(5)?,
                            by: r.get(6)?,
                            updated_at: r.get(7)?,
                            preview_asset_id: r.get(8)?,
                        })
                    },
                )?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    o.add(
        Op::read("content.project_get", "Open a content project")
            .describe("The whole document, or an older version of it."),
        |c: Ctx, i: ProjectAt| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| match i.version {
                Some(v) => at_version(db, &ws, &i.id, v),
                None => get(db, &ws, &i.id),
            })
        },
    );
    o.add(
        Op::write("content.project_save", "Save a content project").describe(
            "Create a project (kind: image, design, video, campaign or walkthrough) or save a new version of one. Pass the version you edited; if someone saved since you get a conflict. Every save is kept in the history.",
        ),
        |c: Ctx, i: ProjectSave| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| save(tx, &ws, i))
        },
    );
    o.add(
        Op::write("content.project_patch", "Change part of a project").describe(
            "Apply small changes at JSON paths to the latest version, such as {op: set, path: /tracks/0/clips/1/speed, value: 1.5}. Use this to edit alongside someone else without overwriting their work.",
        ),
        |c: Ctx, i: ProjectPatch| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let old = get(tx, &ws, &i.id)?;
                let mut body = old.body.clone();
                for p in &i.patches {
                    apply(&mut body, p)?;
                }
                validate(old.kind, &body)?;
                write_version(tx, &ws, &old, None, &body, i.note.as_deref())?;
                get(tx, &ws, &i.id)
            })
        },
    );
    o.add(Op::read("content.project_versions", "See a project's history"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            get(db, &ws, &i.id)?;
            let mut st = db.prepare_cached("SELECT version,title,note,by,at FROM content_project_versions WHERE project_id=? ORDER BY version DESC")?;
            Ok(st
                .query_map([&i.id], |r| Ok(VersionInfo { version: r.get(0)?, title: r.get(1)?, note: r.get(2)?, by: r.get(3)?, at: r.get(4)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
    });
    o.add(
        Op::write("content.project_restore", "Restore an earlier version of a project")
            .describe("Saves the old version as the newest one; nothing is lost."),
        |c: Ctx, i: ProjectRestore| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let cur = get(tx, &ws, &i.id)?;
                cur.expect_version(i.expected_version)?;
                let old = at_version(tx, &ws, &i.id, i.version)?;
                write_version(
                    tx,
                    &ws,
                    &cur,
                    Some(&old.title),
                    &old.body,
                    Some(&format!("Restored version {}", i.version)),
                )?;
                get(tx, &ws, &i.id)
            })
        },
    );
    o.add(
        Op::write("content.review", "Review a project").describe(
            "Move a project through review: submit, approve (owner only), request_changes, withdraw, archive or restore. Editing an approved project sends it back to draft.",
        ),
        |c: Ctx, i: Review| async move {
            let ws = c.workspace()?.to_string();
            let actor = c.actor.clone();
            c.write(|tx| review(tx, &ws, &actor, &i))
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_set_insert_remove() {
        let mut v = json!({"tracks": [{"clips": [{"a": 1}, {"a": 2}]}]});
        apply(&mut v, &Patch::Set { path: "/tracks/0/clips/1/a".into(), value: json!(5) }).unwrap();
        apply(&mut v, &Patch::Insert { path: "/tracks/0/clips/0".into(), value: json!({"a": 0}) }).unwrap();
        apply(&mut v, &Patch::Set { path: "/tracks/0/clips/-".into(), value: json!({"a": 9}) }).unwrap();
        apply(&mut v, &Patch::Remove { path: "/tracks/0/clips/1".into() }).unwrap();
        assert_eq!(v, json!({"tracks": [{"clips": [{"a": 0}, {"a": 5}, {"a": 9}]}]}));
        assert!(apply(&mut v, &Patch::Remove { path: "/tracks/3/clips".into() }).is_err());
    }
}
