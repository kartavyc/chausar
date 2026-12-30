//! A removal review describes the same installed rows the operation will use.
//! Health, newer catalogue entries and the clock do not change what gets removed.

use super::{PackageKind, kinds, lease, package, store};
use crate::catalog::{agent_template, hands};
use chausar_kernel::{Code, Ctx, Error, NewEvent, Result};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use store::{PackageEvent, PackageMachine, Row};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketRemoval {
    pub revision: String,
    /// Consequences for the installed copy, even if its listing now offers a different version.
    pub stays: String,
    /// Includes dependencies reused from earlier installs.
    pub kept: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketRemoveInput {
    pub installation: String,
    /// Echo removal.revision from the installation the owner reviewed.
    #[serde(default)]
    pub expected_revision: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketRemoved {
    pub installation: String,
    pub title: String,
    /// What stays, in plain words.
    pub stays: String,
    /// Dependencies that stay installed, including those reused from earlier installs.
    pub kept: Vec<String>,
}

pub(crate) struct Plan {
    pub row: Row,
    pub review: MarketRemoval,
    pub users: Vec<String>,
    dependencies: Vec<Row>,
    server_review: Option<String>,
    skill_review: Option<String>,
}

// Include item identities and versions even if a replacement has the same title.
// Row's public serialization omits previous and files, so bind their content explicitly.
fn identity(row: &Row) -> serde_json::Value {
    json!([
        row.id,
        row.kind,
        row.package_id,
        row.version,
        row.title,
        row.publisher,
        row.source,
        row.state,
        row.hash,
        package::hash_files(&row.files),
        row.items,
        row.needed_by,
        row.previous.as_ref().map(|p| (&p.version, &p.hash))
    ])
}

fn declared(row: &Row) -> Vec<String> {
    row.files
        .get(package::MANIFEST)
        .and_then(|s| serde_norway::from_str::<package::Manifest>(s).ok())
        .map(|m| m.needs.packages)
        .unwrap_or_default()
}

// A companion can be accepted, edited or removed in Skills without changing
// the package receipt. Version IDs are immutable. Never resolve a lost ID by name.
fn skill_review(db: &rusqlite::Connection, ws: &str, id: &str) -> Result<Option<String>> {
    let mut q = db.prepare_cached(
        "SELECT s.id, s.state, s.origin, v.id, v.state FROM skills s JOIN skill_versions v ON v.skill_id=s.id
         WHERE s.workspace_id=? AND (s.id=?2 OR s.name=lower(?2)) ORDER BY v.version",
    )?;
    let mut rows = q.query(params![ws, id])?;
    let mut parts = vec![];
    while let Some(row) = rows.next()? {
        if row.get::<_, String>(0)? != id {
            return Err(stale());
        }
        parts.push((
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ));
    }
    Ok((!parts.is_empty()).then(|| package::sha256(&json!(parts).to_string())))
}

impl Plan {
    pub async fn read(c: &Ctx, id: &str) -> Result<Self> {
        let ws = c.workspace()?;
        // Read the receipts together, then bind the separate app or skill revision.
        let mut live = c.read(|db| store::live(db, ws))?;
        let index =
            live.iter().position(|r| r.id == id).ok_or_else(|| Error::not_found("installed package", id))?;
        let row = live.remove(index);
        let stays = if row.kind == "agent" && row.files.contains_key(agent_template::FILE) {
            agent_template::STAYS
        } else {
            kinds::stays(PackageKind::parse(&row.kind).unwrap_or(PackageKind::Agent))
        };
        // Older installs and updates can reuse an already installed dependency
        // without writing a needed_by link. Check their installed manifests too.
        let key = format!("{}/{}", row.kind, row.package_id);
        let users: Vec<_> =
            live.iter().filter(|r| row.needed_by.contains(&r.id) || declared(r).contains(&key)).collect();
        let blockers: Vec<_> = users.iter().map(|r| identity(r)).collect();
        let users = users.into_iter().map(|r| r.title.clone()).collect();
        let needs = declared(&row);
        let dependencies: Vec<_> = live
            .into_iter()
            .filter(|r| {
                r.needed_by.contains(&row.id) || needs.contains(&format!("{}/{}", r.kind, r.package_id))
            })
            .collect();
        let kept: Vec<_> = dependencies.iter().map(identity).collect();
        let mut server_review = None;
        let mut skill_reviewed = None;
        if let [item] = row.items.as_slice() {
            if row.kind == "mcp" && item.kind == "mcp" && matches!(c.actor, chausar_kernel::Actor::Owner) {
                let servers = c.call("mcp.list", json!({})).await?;
                server_review = servers
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|s| s["id"] == item.id && s["workspace_id"] == ws)
                    .and_then(|s| s["removal_review"].as_str())
                    .map(str::to_owned);
            } else if row.kind == "skill" && item.kind == "skill" {
                skill_reviewed = c.read(|db| skill_review(db, ws, &item.id))?;
            }
        }
        let revision = package::sha256(&serde_json::to_string(&(
            ws,
            identity(&row),
            stays,
            blockers,
            kept,
            &server_review,
            &skill_reviewed,
        ))?);
        let kept = dependencies.iter().map(|r| r.title.clone()).collect();
        Ok(Self {
            row,
            review: MarketRemoval { revision, stays: stays.into(), kept },
            users,
            dependencies,
            server_review,
            skill_review: skill_reviewed,
        })
    }

    // Only these packages were recorded with this installation. A reused
    // dependency stays too, but must not be reported as newly installed.
    pub fn linked(&self) -> impl Iterator<Item = &Row> {
        self.dependencies.iter().filter(|r| r.needed_by.contains(&self.row.id))
    }
}

fn stale() -> Error {
    Error::conflict("This installation changed. Close and review it again.")
        .data(json!({"conflict": "stale_removal"}))
}

pub(crate) async fn remove(c: &Ctx, input: MarketRemoveInput) -> Result<MarketRemoved> {
    let ws = c.workspace()?;
    let _lease = lease::packages(c)?;
    let plan = match Plan::read(c, &input.installation).await {
        Err(e) if e.code == Code::NotFound && input.expected_revision.is_some() => {
            // A known, removed copy is stale. Never disclose ids from another workspace.
            c.read(|db| store::get(db, ws, &input.installation))?;
            return Err(stale());
        }
        result => result?,
    };
    let row = &plan.row;
    if row.state != "installed"
        || input.expected_revision.as_ref().is_some_and(|r| r != &plan.review.revision)
    {
        return Err(stale());
    }
    // The kernel evaluates facts before the handler takes the lease. Recheck an
    // approved call under it, including requests from clients that only sent an id.
    if let Some(id) = c.approval() {
        let approval = c.read(|db| chausar_kernel::approval::get(db, id))?;
        if approval.tool == "market.remove" && approval.facts.content.as_ref() != Some(&plan.review.revision)
        {
            return Err(stale());
        }
    }
    if !plan.users.is_empty() {
        let users = plan.users.join(", ");
        return Err(Error::conflict(format!("This package is still needed by {users}."))
            .recovery("Remove that first."));
    }
    if matches!(row.kind.as_str(), "mcp" | "skill")
        && !matches!(row.items.as_slice(), [item] if item.kind == row.kind)
    {
        return Err(stale());
    }
    let o = hands(c);
    for m in row.items.iter().rev() {
        if m.kind == "mcp" && row.kind == "mcp" {
            if let Some(review) = &plan.server_review {
                o.call("mcp.remove", json!({"id":m.id,"review":review})).await?;
            } else if c.read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mcp_servers
                     WHERE workspace_id=? AND id=? AND state<>'removed')",
                    params![ws, m.id],
                    |r| r.get::<_, bool>(0),
                )?)
            })? {
                return Err(stale());
            }
        } else if m.kind == "skill" && row.kind == "skill" {
            if let Some(review) = plan.skill_review.clone() {
                let id = m.id.clone();
                let ws = ws.to_owned();
                let guarded = o.clone().with_write_check(move |db| {
                    if skill_review(db, &ws, &id)?.as_ref() != Some(&review) {
                        return Err(stale());
                    }
                    Ok(())
                });
                kinds::take_away(&guarded, m, false).await?;
            }
        } else {
            kinds::take_away(&o, m, false).await?;
        }
    }
    c.write(|tx| {
        tx.advance::<PackageMachine>(&row.id, PackageEvent::Remove, None)?;
        for r in plan.linked() {
            let by: Vec<&String> = r.needed_by.iter().filter(|x| **x != row.id).collect();
            tx.execute(
                "UPDATE market_packages SET needed_by=? WHERE id=? AND workspace_id=?",
                params![serde_json::to_string(&by)?, r.id, ws],
            )?;
        }
        tx.emit(NewEvent::new(
            ws,
            "market",
            "removed",
            &row.id,
            json!({"kind": row.kind, "id": row.package_id}),
        ))?;
        Ok(())
    })?;
    Ok(MarketRemoved {
        kept: plan.review.kept,
        installation: plan.row.id,
        title: plan.row.title,
        stays: plan.review.stays,
    })
}
