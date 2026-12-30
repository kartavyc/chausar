//! A directory row, the review and the update must agree about the exact same
//! source and leaf skills. Names, task descriptions and server URLs are never keys.
use super::{
    life,
    package::{self, PackageKind},
    preview::Here,
    sources::Entry,
    store,
};
use chausar_kernel::{Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketAppReview {
    pub content: String,
    pub skills: Vec<MarketAppSkill>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketAppSkill {
    pub id: String,
    pub title: String,
    pub summary: String,
    /// Exact purpose from the reviewed SKILL.md, never the owner's edited skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub version: String,
    pub status: MarketAppSkillStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarketAppSkillStatus {
    New,
    Saved,
    Update,
    Conflict,
}

pub(super) const CHANGED: &str =
    "This update needs the original skill. Check your saved version and any pending changes in Skills.";

pub(super) const REVIEW: &str = "Review the matching skill first. Your saved copy will stay as it is.";

pub(super) fn description(skill: &package::Package) -> Option<String> {
    let text = super::content::skill(skill).ok()?;
    let (header, body, _) = crate::load::front_matter(text.trim_start_matches('\u{feff}').trim_start())?;
    let header: serde_json::Value = serde_norway::from_str(header).ok()?;
    let description = header["description"].as_str()?.trim();
    if !skill.manifest.needs.packages.is_empty()
        || body.trim().is_empty()
        || body.trim().len() > 200_000
        || super::kinds::skill_name(text).ok()?.is_empty()
        || description.is_empty()
        || description.chars().count() > 1024
    {
        return None;
    }
    Some(description.to_owned())
}

// The package receipt survives edits in Skills. Do not offer to replace an
// owner's later version, a pending suggestion or a namesake from elsewhere.
pub(super) fn intact(c: &Ctx, row: &store::Row, skill: &Entry) -> Result<bool> {
    let Some(package) = skill.package() else { return Ok(false) };
    let name = super::kinds::skill_name(super::content::skill(package)?)?;
    let [item] = row.items.as_slice() else { return Ok(false) };
    if item.kind != "skill" {
        return Ok(false);
    }
    let ws = c.workspace()?;
    let origin = format!("market:skill/{}", row.package_id);
    let scoped = format!("playbook:{origin}:{}", row.id);
    c.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM skills s JOIN skill_versions v ON v.skill_id=s.id
             WHERE s.workspace_id=?1 AND s.id=?2 AND v.version=?3 AND s.name=?6 AND (
               (s.origin=?4 AND s.state='draft' AND v.state='proposed') OR
               (s.origin IN (?4,?5) AND s.state='active' AND v.state='current'
                AND NOT EXISTS(SELECT 1 FROM skill_versions p WHERE p.skill_id=s.id AND p.state='proposed'))
             ))",
            rusqlite::params![ws, item.id, item.version, scoped, origin, name],
            |r| r.get(0),
        )?)
    })
}

// A skill created by the owner has no marketplace receipt. Check its actual
// workspace name, which can differ from the package ID or its display title.
pub(super) fn check_new_name(db: &rusqlite::Connection, ws: &str, skill: &Entry) -> Result<()> {
    let package = skill.package().ok_or_else(|| Error::conflict(REVIEW))?;
    let name = super::kinds::skill_name(super::content::skill(package)?)?;
    let taken: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM skills WHERE workspace_id=? AND name=?)",
        [ws, &name],
        |r| r.get(0),
    )?;
    if taken {
        return Err(Error::conflict(REVIEW));
    }
    Ok(())
}

fn status(c: &Ctx, skill: &Entry, here: &Here) -> MarketAppSkillStatus {
    use MarketAppSkillStatus::*;
    let Some(row) = here.installed.iter().find(|r| r.kind == "skill" && r.package_id == skill.id) else {
        if matches!(c.actor, chausar_kernel::Actor::Owner)
            && c.read(|db| check_new_name(db, c.workspace()?, skill)).is_err()
        {
            return Conflict;
        }
        return New;
    };
    if !life::same_source(row, skill) || !intact(c, row, skill).unwrap_or(false) {
        Conflict
    } else if skill.package().is_some_and(|p| p.hash == row.hash) {
        Saved
    } else if package::newer(&skill.version, &row.version) {
        Update
    } else {
        Conflict
    }
}

pub(super) fn review(c: &Ctx, e: &Entry, all: &[Entry], here: &Here) -> Option<MarketAppReview> {
    if e.kind != PackageKind::Mcp {
        return None;
    }
    let plan = life::order(all, e, &here.installed).ok()?;
    let skills = plan
        .iter()
        .filter(|s| s.kind == PackageKind::Skill)
        .map(|s| MarketAppSkill {
            id: s.id.clone(),
            title: s.title.clone(),
            summary: s.summary.clone(),
            description: if matches!(c.actor, chausar_kernel::Actor::Owner) {
                s.package().and_then(description)
            } else {
                None
            },
            version: s.version.clone(),
            status: status(c, s, here),
        })
        .collect();
    Some(MarketAppReview { content: life::plan_hash(&plan), skills })
}

pub(super) fn update_hash(e: &Entry, all: &[Entry]) -> Result<String> {
    if e.kind == PackageKind::Mcp {
        return Ok(life::plan_hash(&life::order(all, e, &[])?));
    }
    e.hash().ok_or_else(|| Error::internal("not a package"))
}

// Updating the app never upgrades or adopts a skill. Check its installed
// receipt and the actual revision, including a still-unaccepted proposal.
pub(super) async fn check_update(
    c: &Ctx,
    row: &store::Row,
    app: &Entry,
    all: &[Entry],
    here: &Here,
) -> Result<Ctx> {
    let mut guarded = c.clone();
    let plan = life::order(all, app, &here.installed)?;
    for skill in plan.into_iter().filter(|x| x.kind == PackageKind::Skill) {
        let installed = here
            .installed
            .iter()
            .find(|r| r.kind == "skill" && r.package_id == skill.id && r.needed_by.contains(&row.id))
            .ok_or_else(|| Error::conflict(REVIEW))?;
        guarded =
            life::check_companion(&guarded, skill, installed).await.map_err(|_| Error::conflict(REVIEW))?;
    }
    Ok(guarded)
}

// An update of an unaccepted app skill must replace only that proposal.
// Ordinary skills.save from the owner would put the new words straight into use.
pub(super) async fn change_draft(
    c: &Ctx,
    row: &store::Row,
    new: &package::Package,
) -> Result<Option<Vec<store::Made>>> {
    use super::{content, kinds};
    use rusqlite::params;
    use serde_json::json;

    let [item] = row.items.as_slice() else { return Ok(None) };
    if row.kind != "skill" || item.kind != "skill" {
        return Ok(None);
    }
    let skill = c.call("skills.get", json!({"id":item.id})).await?;
    if skill["state"] != "draft" {
        return Ok(None);
    }
    let origin = format!("playbook:{}:{}", kinds::origin(new), row.id);
    let name = kinds::skill_name(content::skill(new)?)?;
    let id = item.id.clone();
    let ws = c.workspace()?.to_owned();
    let version = item.version.ok_or_else(|| Error::conflict(REVIEW))?;
    let input = json!({
        "id": id, "origin": origin, "skill_md": content::skill(new)?,
        "files": content::skill_files(new),
        "why": format!("Version {} from the marketplace", new.manifest.version)
    });
    let guarded = c.clone().with_write_check(move |db| {
        let intact: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM skills s JOIN skill_versions v ON s.id=v.skill_id
             WHERE s.workspace_id=? AND s.id=? AND s.origin=? AND s.name=? AND s.state='draft'
             AND v.version=? AND v.state='proposed')",
            params![ws, id, origin, name, version],
            |r| r.get(0),
        )?;
        if !intact {
            return Err(Error::conflict(REVIEW));
        }
        Ok(())
    });
    let saved = guarded.call("skills.save", input).await?;
    let next = saved["proposed"]["version"].as_i64().ok_or_else(|| Error::conflict(REVIEW))?;
    Ok(Some(vec![store::Made { version: Some(next), ..item.clone() }]))
}
