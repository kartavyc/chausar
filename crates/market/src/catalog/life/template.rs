//! A template identifies the installed package, never an agent or skill with a similar name.
use super::{BTreeMap, Entry, Made, MarketInstalled, Package, PackageKind, store, view};
use crate::catalog::{agent_template, community, companions, sign::Identity};
use chausar_kernel::{Ctx, Error, Result, new_id};
use rusqlite::{Connection, params};
use serde_json::json;

pub(super) fn already(e: &Entry) -> Error {
    Error::conflict(format!("{} is already installed.", e.title)).recovery("Update it from its page instead.")
}

pub(in crate::catalog) fn same_source(row: &store::Row, e: &Entry) -> bool {
    row.state == "installed"
        && row.source["id"] == e.source.id.as_str()
        && row.publisher["id"] == e.publisher.id.as_str()
        && row.publisher["key"].as_str() == e.identity.key()
        && !matches!(e.identity, Identity::Broken { .. })
}

/// Reopening an older version is not an update. In particular, do not repopulate skills,
/// rewrite the profile, restore an archived agent or start anything on the owner's behalf.
pub(super) async fn reopen(c: &Ctx, e: &Entry, row: &store::Row) -> Result<MarketInstalled> {
    let Some(item) = row.items.first() else { return Err(already(e)) };
    let shared = row.files.contains_key(agent_template::FILE);
    if e.kind != PackageKind::Agent
        || item.kind != "agent"
        || (!shared && row.items.len() != 1)
        || !same_source(row, e)
        || (row.version == e.version && e.hash().as_ref() != Some(&row.hash))
    {
        return Err(already(e));
    }
    let out = view(c, &row.id, vec![]).await?;
    let agent = c.call("agents.get", json!({"id": item.id})).await?;
    let ws = c.workspace()?;
    let expected = if shared {
        agent_template::origin(e.package().expect("file package"))
    } else {
        format!("market:agent/{}", e.id)
    };
    if agent["workspace_id"] != ws
        || agent["id"] != item.id.as_str()
        || agent["origin"] != expected
        || agent["hidden"] != false
        || !matches!(agent["state"].as_str(), Some("active" | "paused"))
    {
        return Err(Error::conflict("This agent is no longer available.")
            .recovery("Review the installed agent in Marketplace."));
    }
    c.read(|db| {
        community::current(db, &e.source.id, e.package().expect("file package"))?;
        let now = store::get(db, ws, &row.id)?;
        if now.state != "installed" || now.items != row.items || now.hash != row.hash {
            return Err(already(e));
        }
        Ok(out)
    })
}

fn changed() -> Error {
    Error::conflict("The installed skill no longer matches this template.")
        .recovery("Check the skill and its publisher in Marketplace before trying again.")
}

/// Recheck both the installation and the actual revision under the writer lock when granting
/// access. A disabled, removed, edited or substituted skill must never fall back to all skills.
#[derive(Clone)]
pub(super) struct Kept {
    pub installation: String,
    pub item: Made,
    hash: String,
    origin: String,
    draft: bool,
    paired: bool,
    pub package: String,
}

impl Kept {
    pub fn check(&self, db: &Connection, ws: &str) -> Result<()> {
        let row = store::get(db, ws, &self.installation)?;
        let valid: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM skills s JOIN skill_versions v ON v.skill_id=s.id
             WHERE s.workspace_id=? AND s.id=? AND s.origin=? AND v.version=?
               AND s.state=? AND v.state=?
               AND (NOT ? OR NOT EXISTS(SELECT 1 FROM skill_versions p
                    WHERE p.skill_id=s.id AND p.state='proposed' AND p.id<>v.id)))",
            params![
                ws,
                self.item.id,
                self.origin,
                self.item.version,
                if self.draft { "draft" } else { "active" },
                if self.draft { "proposed" } else { "current" },
                self.paired
            ],
            |r| r.get(0),
        )?;
        if !valid
            || row.state != "installed"
            || row.hash != self.hash
            || row.items.as_slice() != std::slice::from_ref(&self.item)
        {
            return Err(changed());
        }
        Ok(())
    }
}

pub(in crate::catalog) async fn check_companion(c: &Ctx, e: &Entry, row: &store::Row) -> Result<Ctx> {
    let kept = kept_skill(&crate::catalog::hands(c), e, row, true).await?;
    let ws = c.workspace()?.to_owned();
    Ok(c.clone().with_write_check(move |db| kept.check(db, &ws)))
}

async fn kept_skill(c: &Ctx, e: &Entry, row: &store::Row, paired: bool) -> Result<Kept> {
    let [item] = row.items.as_slice() else { return Err(changed()) };
    if !same_source(row, e)
        || e.hash().as_ref() != Some(&row.hash)
        || item.kind != "skill"
        || item.version.is_none()
    {
        return Err(changed());
    }
    let skill = c.call("skills.get", json!({"id": item.id})).await?;
    let ws = c.workspace()?;
    if skill["workspace_id"] != ws || skill["id"] != item.id.as_str() {
        return Err(changed());
    }
    let origin = format!("market:skill/{}", e.id);
    let scoped = format!("playbook:{origin}:{}", row.id);
    let companion = paired && skill["origin"] == scoped;
    let kept = Kept {
        paired,
        draft: companion && skill["state"] == "draft",
        origin: if companion { scoped } else { origin },
        installation: row.id.clone(),
        item: item.clone(),
        hash: row.hash.clone(),
        package: format!("skill/{}", e.id),
    };
    c.read(|db| kept.check(db, ws))?;
    Ok(kept)
}

pub(super) async fn assign(
    c: &Ctx,
    p: &Package,
    made: &mut Vec<Made>,
    skills: &BTreeMap<String, Made>,
    kept: &[Kept],
) -> Result<()> {
    if let Some(template) = agent_template::read(p)? {
        return template.finish_install(c, p, made).await;
    }
    let agent = &made[0].id;
    let mut ids = vec![];
    for key in p.manifest.needs.packages.iter().filter(|s| s.starts_with("skill/")) {
        let id = &skills.get(key).ok_or_else(changed)?.id;
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    if !ids.is_empty() {
        let ws = c.workspace()?.to_owned();
        let kept = kept.to_vec();
        c.clone()
            .with_write_check(move |db| {
                for skill in &kept {
                    skill.check(db, &ws)?;
                }
                Ok(())
            })
            .call("agents.update", json!({"id": agent, "expected_skills":["@none"], "skills": ids}))
            .await?;
    }
    Ok(())
}

pub(super) struct Reserved<'a> {
    pub fresh: Vec<(&'a Entry, String)>,
    pub kept: Vec<Kept>,
}

pub(super) async fn reserve<'a>(
    c: &Ctx,
    hands: &Ctx,
    plan: &[&'a Entry],
    installed: &[store::Row],
    paired: bool,
) -> Result<Reserved<'a>> {
    let ws = c.workspace()?;
    let mut kept = vec![];
    let mut fresh = vec![];
    for x in plan {
        if let Some(row) = installed
            .iter()
            .find(|r| r.kind == "skill" && x.kind == PackageKind::Skill && r.package_id == x.id)
        {
            kept.push(kept_skill(hands, x, row, paired).await?);
        } else {
            fresh.push((*x, new_id("mkp")));
        }
    }
    let group = paired.then(|| &fresh.last().expect("main app").1);
    // Reserve the whole plan together. Two windows may have reviewed the same empty
    // workspace, but only one can claim the template, even if it needs no new skills.
    c.write(|tx| {
        for x in plan {
            community::current(tx, &x.source.id, x.package().expect("checked above"))?;
        }
        for (x, rid) in &fresh {
            // A new workspace skill may have appeared since the owner reviewed the app.
            // Fail before recording any installation. The eventual save is create-only too.
            if paired && x.kind == PackageKind::Skill {
                companions::check_new_name(tx, ws, x)?;
            }
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM market_packages WHERE workspace_id=? AND kind=? AND package_id=? AND state IN ('installing','installed'))",
                params![ws, x.kind.as_str(), x.id], |r| r.get::<_, bool>(0),
            )? {
                return Err(already(x));
            }
            let xp = x.package().expect("checked above");
            let publisher = json!({"id": xp.manifest.publisher.id, "name": xp.manifest.publisher.name, "key": x.identity.key()});
            tx.execute(
                "INSERT INTO market_packages(id, workspace_id, kind, package_id, version, title, publisher, source, state, hash, files, created_at, updated_at, app_install)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'installing', ?9, ?10, ?11, ?11, ?12)",
                params![rid, ws, x.kind.as_str(), x.id, x.version, x.title, publisher.to_string(), json!({"id": x.source.id, "title": x.source.title}).to_string(), xp.hash, serde_json::to_string(&xp.files)?, tx.now, group],
            )?;
        }
        if let Some(main) = group {
            tx.emit(chausar_kernel::NewEvent::new(ws, "market", "app_started", main, json!({})))?;
        }
        Ok(())
    })?;
    Ok(Reserved { fresh, kept })
}
