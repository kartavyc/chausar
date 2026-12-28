//! Packages shared with the workspaces on one engine. Approval never grants install or
//! execution rights. Pending and retired revisions are never catalogue entries.
mod edition;
pub mod links;

use super::package::{self, Package, PackageKind};
use super::sources::{Entry, SourceRef};
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Dispatch, Effect, Empty, Error, Facts, Migration, NewEvent, Op, Result, Setup,
    Tx, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const MIGRATIONS: [Migration; 2] = [
    Migration { module: "market_catalog", version: 2, sql: include_str!("schema.sql") },
    Migration { module: "market_catalog", version: 3, sql: include_str!("feedback.sql") },
];

chausar_kernel::machine! {
    /// A single immutable edition offered for local sharing.
    SubmissionMachine: "market_submission" on "market_submissions";
    states SubmissionState {
        Pending = "pending" ("Waiting for review."),
        Published = "published" ("Listed on this service."),
        Declined = "declined" final ("Changes requested."),
        Superseded = "superseded" final ("A newer version is listed."),
        Withdrawn = "withdrawn" final ("No longer offered."),
    }
    events SubmissionEvent {
        Approve = "approve", Decline = "decline", Replace = "replace", Withdraw = "withdraw",
    }
    Pending: Approve => Published, Decline => Declined, Withdraw => Withdrawn;
    Published: Replace => Superseded, Withdraw => Withdrawn;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarketDraft {
    pub kind: PackageKind,
    /// A local agent, skill, workflow or dashboard id, or a playbook installation.
    pub item: String,
    /// Only explicitly assigned, reviewed text skills of the selected agent.
    #[serde(default)]
    pub skill_ids: Vec<String>,
    /// Only paused recurring prompts for that agent.
    #[serde(default)]
    pub routine_ids: Vec<String>,
    /// Include only this revision of the selected agent's local picture. Omit to share no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait_revision: Option<String>,
    pub version: String,
    pub changes: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketSubmit {
    pub draft: MarketDraft,
    pub fingerprint: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketRevision {
    pub id: String,
    pub fingerprint: String,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarketDecision {
    Approve,
    Privacy,
    Permissions,
    Rights,
    Instructions,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketReview {
    pub revision: MarketRevision,
    pub decision: MarketDecision,
    /// Private feedback for the submitting workspace, only when requesting changes.
    pub feedback: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketSubmission {
    pub id: String,
    pub source: String,
    pub kind: PackageKind,
    pub package_id: String,
    pub version: String,
    pub title: String,
    pub changes: String,
    pub fingerprint: String,
    pub state: SubmissionState,
    pub decision: Option<MarketDecision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketSubmissions {
    pub can_review: bool,
    pub items: Vec<MarketSubmission>,
    /// Local management handles, never the secret URLs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_links: Option<Vec<links::MarketPreviewLink>>,
    /// The pending submissions across this service, visible only on the host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_queue: Option<Vec<QueuedSubmission>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueuedSubmission {
    pub submission: MarketSubmission,
    pub workspace_name: String,
}

fn owner(c: &Ctx, review: bool) -> Result<&str> {
    if !matches!(c.actor, Actor::Owner) || (review && !c.is_host_owner()) {
        return Err(Error::new(Code::Denied, "Only the owner on the host can review submissions."));
    }
    c.workspace()
}

fn changed() -> Error {
    Error::conflict("This version changed or is no longer available. Open the list again.")
}

fn load(r: &rusqlite::Row) -> rusqlite::Result<MarketSubmission> {
    use chausar_kernel::db::enum_col;
    Ok(MarketSubmission {
        id: r.get("id")?,
        source: r.get("source")?,
        kind: enum_col(r, "kind")?,
        package_id: r.get("package_id")?,
        title: r.get("title")?,
        version: r.get("version")?,
        changes: r.get("changes")?,
        fingerprint: r.get("fingerprint")?,
        state: enum_col(r, "state")?,
        decision: if r.get::<_, Option<String>>("decision")?.is_some() {
            Some(enum_col(r, "decision")?)
        } else {
            None
        },
        feedback: r.get("feedback")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

fn get(db: &Connection, ws: &str, i: &MarketRevision) -> Result<MarketSubmission> {
    db.query_row(
        "SELECT * FROM market_submissions WHERE workspace_id=? AND id=? AND fingerprint=?",
        params![ws, i.id, i.fingerprint],
        load,
    )
    .optional()?
    .ok_or_else(changed)
}

fn pending(db: &Connection, i: &MarketRevision) -> Result<(String, MarketSubmission)> {
    db.query_row(
        "SELECT * FROM market_submissions WHERE id=? AND fingerprint=? AND state='pending'",
        params![i.id, i.fingerprint],
        |r| Ok((r.get("workspace_id")?, load(r)?)),
    )
    .optional()?
    .ok_or_else(changed)
}

fn revisions(c: &Ctx) -> Result<MarketSubmissions> {
    let ws = owner(c, false)?;
    c.read(|db| {
        let mut stmt = db.prepare(
            "SELECT * FROM market_submissions WHERE workspace_id=? ORDER BY created_at DESC, id DESC",
        )?;
        let items = stmt.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?;
        let can_review = c.is_host_owner();
        let review_queue = if can_review {
            let mut queue = db.prepare(
                "SELECT s.*, w.name AS workspace_name
                 FROM market_submissions s JOIN workspaces w ON w.id=s.workspace_id
                 WHERE s.state='pending' ORDER BY s.created_at, s.id",
            )?;
            Some(
                queue
                    .query_map([], |r| {
                        Ok(QueuedSubmission {
                            submission: load(r)?,
                            workspace_name: r.get("workspace_name")?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?,
            )
        } else {
            None
        };
        let preview_links = can_review.then(|| links::list(c, db, ws)).transpose()?;
        Ok(MarketSubmissions { can_review, items, review_queue, preview_links })
    })
}

fn catalogue_changed(tx: &Tx) -> Result<()> {
    // Invalidate other workspaces without exposing the source, person or version.
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "market".into(),
        kind: "catalogue".into(),
        entity_id: "shared".into(),
        data: json!({}),
    })?;
    Ok(())
}

fn event(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "market", "submission", id, json!({})))?;
    Ok(())
}

async fn submit(c: &Ctx, i: MarketSubmit) -> Result<MarketSubmission> {
    let ws = owner(c, false)?;
    let edition = edition::draft(c, &i.draft).await?;
    if edition.fingerprint != i.fingerprint {
        return Err(changed());
    }
    let key = MarketRevision { id: new_id("sub"), fingerprint: i.fingerprint };
    c.write(|tx| {
        // The privacy scan can take time. Recheck consent against the live source under the lock.
        if let Some(revision) = &i.draft.portrait_revision
            && !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM agents a JOIN agent_portraits p ON p.agent_id=a.id
                 WHERE a.workspace_id=? AND a.id=? AND a.state='active' AND NOT a.hidden AND NOT a.lead
                   AND p.revision=?)",
                params![ws, i.draft.item, revision],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(changed());
        }
        let mut stmt = tx.prepare(
            "SELECT version,state,fingerprint FROM market_submissions WHERE workspace_id=? AND source=?",
        )?;
        let old_versions = stmt.query_map(params![ws, edition.source], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        for row in old_versions {
            let (old, state, fingerprint) = row?;
            if state == "pending" {
                return Err(Error::conflict(
                    "A version is waiting for review. Withdraw it before submitting another.",
                ));
            }
            if state == "declined" && fingerprint == key.fingerprint {
                return Err(Error::conflict("Edit the rejected version before submitting it again."));
            }
            if state != "declined" && !package::newer(&edition.version, &old) {
                return Err(Error::conflict("Use a newer version number for this release."));
            }
        }
        tx.execute(
            "INSERT INTO market_submissions(
                id,workspace_id,source,kind,package_id,title,version,changes,
                fingerprint,state,files,created_at,updated_at)
             VALUES (?,?,?,?,?,?,?,?,?,'pending',?,?,?)",
            params![
                key.id,
                ws,
                edition.source,
                edition.kind.as_str(),
                edition.package_id,
                edition.title,
                edition.version,
                edition.changes,
                key.fingerprint,
                serde_json::to_string(&edition.files)?,
                tx.now,
                tx.now,
            ],
        )?;
        event(tx, ws, &key.id)?;
        get(tx, ws, &key)
    })
}

fn retire(tx: &Tx, id: &str, action: SubmissionEvent) -> Result<()> {
    tx.advance::<SubmissionMachine>(id, action, None)?;
    tx.execute("UPDATE market_submissions SET files=NULL WHERE id=?", [id])?;
    Ok(())
}

fn withdraw(c: &Ctx, i: MarketRevision) -> Result<()> {
    let ws = owner(c, false)?;
    c.write(|tx| {
        let row = get(tx, ws, &i)?;
        if !matches!(row.state, SubmissionState::Pending | SubmissionState::Published) {
            return Err(changed());
        }
        retire(tx, &row.id, SubmissionEvent::Withdraw)?;
        if row.state == SubmissionState::Published {
            catalogue_changed(tx)?;
        }
        event(tx, ws, &row.id)
    })
}

fn decide(c: &Ctx, i: &MarketReview, feedback: Option<&str>) -> Result<MarketSubmission> {
    c.write(|tx| {
        let (ws, row) = pending(tx, &i.revision)?;
        if matches!(i.decision, MarketDecision::Approve) {
            let previous: Option<String> = tx
                .query_row(
                    "SELECT id FROM market_submissions
                 WHERE workspace_id=? AND source=? AND state='published'",
                    params![ws, row.source],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = previous {
                retire(tx, &id, SubmissionEvent::Replace)?;
            }
            tx.advance::<SubmissionMachine>(&row.id, SubmissionEvent::Approve, None)?;
            catalogue_changed(tx)?;
        } else {
            retire(tx, &row.id, SubmissionEvent::Decline)?;
        }
        tx.execute(
            "UPDATE market_submissions SET decision=?, feedback=? WHERE id=?",
            params![chausar_kernel::db::enum_str(&i.decision)?, feedback, row.id],
        )?;
        event(tx, &ws, &row.id)?;
        get(tx, &ws, &i.revision)
    })
}

fn feedback(i: &MarketReview) -> Result<Option<&str>> {
    let Some(text) = i.feedback.as_deref().map(str::trim) else {
        // A category alone remains a valid reason for older clients.
        return Ok(None);
    };
    if matches!(i.decision, MarketDecision::Approve)
        || text.is_empty()
        || text.chars().count() > 500
        || text.chars().any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        || !crate::lint::secrets(text).is_empty()
    {
        return Err(Error::invalid("Give a review reason of 1 to 500 characters without secrets."));
    }
    Ok(Some(text))
}

async fn review(c: &Ctx, i: MarketReview) -> Result<MarketSubmission> {
    owner(c, true)?;
    let feedback = feedback(&i)?;
    if !matches!(i.decision, MarketDecision::Approve) {
        return decide(c, &i, feedback);
    }
    // Repeat privacy checks in the submitting workspace, on the frozen copy.
    let (ws, p, source) = edition::snapshot(c, &i.revision)?;
    let origin = c.k.ctx(c.actor.clone(), Some(&ws)).with_cancel(c.cancel.clone());
    edition::inspect(&origin, p, source).await?;
    let key = format!("market.review:{}:{}", i.revision.id, i.revision.fingerprint);
    origin
        .external(
            "market.review",
            &key,
            "Share this version with all workspaces on this service",
            json!({"id":i.revision.id,"fingerprint":i.revision.fingerprint}),
            || async {
                match decide(&origin, &i, None) {
                    Ok(row) => Dispatch::Confirmed(json!({"id":row.id})),
                    Err(e) => Dispatch::Rejected(e),
                }
            },
        )
        .await?;
    c.read(|db| get(db, &ws, &i.revision))
}

async fn review_facts(c: Ctx, input: serde_json::Value) -> Facts {
    let Ok(i) = serde_json::from_value::<MarketReview>(input) else {
        return Facts { effect: Some(Effect::Publish), ..Default::default() };
    };
    let mut facts = Facts {
        effect: Some(if matches!(i.decision, MarketDecision::Approve) {
            Effect::Publish
        } else {
            Effect::Write
        }),
        ..Default::default()
    };
    if owner(&c, true).is_ok()
        && let Ok((_, row)) = c.read(|db| pending(db, &i.revision))
    {
        facts.object_id = Some(row.id);
        facts.content = Some(row.fingerprint);
    }
    facts
}

fn source(id: String) -> SourceRef {
    SourceRef { id, kind: "shared".into(), title: "Shared here".into(), organisation: false }
}

pub fn published(db: &Connection) -> Result<Vec<Entry>> {
    let mut stmt =
        db.prepare("SELECT source,files,fingerprint FROM market_submissions WHERE state='published'")?;
    let rows =
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = vec![];
    for row in rows {
        let (s, files, fingerprint) = row?;
        let p = edition::parse(&files, &fingerprint)?;
        out.push(Entry::from_package(p, source(s)));
    }
    Ok(out)
}

pub fn current(db: &Connection, source: &str, p: &Package) -> Result<()> {
    if source.starts_with("shared-") {
        let fingerprint = package::sha256(&package::to_file(&p.files));
        let ok: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM market_submissions
                           WHERE state='published' AND source=? AND fingerprint=?)",
            params![source, fingerprint],
            |r| r.get(0),
        )?;
        if !ok {
            return Err(changed());
        }
    }
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.machine::<SubmissionMachine>();
    links::register(s);
    let o = &mut s.ops;
    o.add(
        Op::read("market.submissions", "Review sharing history").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move { revisions(&c) },
    );
    o.add(
        Op::read("market.share_preview", "Preview what will be shared").ui_only().owner_only(),
        |c: Ctx, i: MarketDraft| async move { edition::draft(&c, &i).await },
    );
    o.add(
        Op::new(Effect::Admin, "market.submit", "Submit a version for review").ui_only(),
        |c: Ctx, i: MarketSubmit| async move { submit(&c, i).await },
    );
    o.add(
        Op::read("market.review_files", "Read the submitted files").ui_only().owner_only(),
        |c: Ctx, i: MarketRevision| async move { edition::review(&c, &i) },
    );
    o.add(
        Op::write("market.review", "Decide whether to share this version").ui_only().facts_in(review_facts),
        |c: Ctx, i: MarketReview| async move { review(&c, i).await },
    );
    o.add(
        Op::new(Effect::Admin, "market.withdraw", "Withdraw a shared version").ui_only(),
        |c: Ctx, i: MarketRevision| async move {
            withdraw(&c, i)?;
            Ok(DONE)
        },
    );
}

/// A playbook starts through playbooks.install. Check that the exact shared files seen in
/// its preview are still available in the transaction that takes the local copy.
pub fn playbook(
    db: &Connection,
    source: &str,
    files: &BTreeMap<String, String>,
) -> Result<serde_json::Value> {
    let (raw, hash): (String, String) = db
        .query_row(
            "SELECT files,fingerprint FROM market_submissions
         WHERE source=? AND state='published' AND kind='playbook'",
            [source],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(changed)?;
    let mut p = edition::parse(&raw, &hash)?;
    let mut headers = BTreeMap::new();
    for name in [package::MANIFEST, package::SIGNATURE] {
        if let Some(text) = p.files.remove(name) {
            headers.insert(name, text);
        }
    }
    if &p.files != files {
        return Err(changed());
    }
    // Keep only the manifest and possible signature alongside the receiver's existing
    // local playbook, so a later withdrawal cannot hide its pause or remove buttons.
    Ok(json!({"kind":"files","shared_source":source,"headers":headers}))
}

fn retained(entries: &mut Vec<Entry>, id: &str, files: BTreeMap<String, String>) -> Result<()> {
    let mut copied = source(id.into());
    copied.title = "Installed copy".into();
    copied.kind = "copy".into();
    entries.push(Entry::from_package(package::parse(files)?, copied));
    Ok(())
}

/// A withdrawal removes the offer, never the receiver's own copy or access to its controls.
/// Only use this when reading an installed item, never when resolving an install or update.
pub fn include_copies(c: &Ctx, entries: &mut Vec<Entry>) -> Result<()> {
    let ws = c.workspace()?;
    for row in c.read(|db| super::store::live(db, ws))? {
        let Some(id) = row.source["id"].as_str().filter(|s| s.starts_with("shared-")) else { continue };
        if entries.iter().any(|e| e.source.id == id) {
            continue;
        }
        retained(entries, id, row.files)?;
    }
    c.read(|db| {
        let mut stmt = db.prepare(
            "SELECT source,files FROM market_installations
             WHERE workspace_id=? AND kind='playbook' AND state!='removed'
             AND json_extract(source,'$.shared_source') IS NOT NULL",
        )?;
        let rows = stmt.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (source, raw) = row?;
            let origin: serde_json::Value = serde_json::from_str(&source)?;
            let Some(id) = origin["shared_source"].as_str() else { continue };
            if entries.iter().any(|e| e.source.id == id) {
                continue;
            }
            let mut files: BTreeMap<String, String> = serde_json::from_str(&raw)?;
            let headers: BTreeMap<String, String> = serde_json::from_value(origin["headers"].clone())?;
            files.extend(headers);
            retained(entries, id, files)?;
        }
        Ok(())
    })
}
