//! Installing, updating, going back and removing. Everything that could stop an install is
//! checked before anything is written; a part that fails takes every part made so far away again.

pub(super) mod paired;
mod removal;
mod template;
pub(super) use template::{check_companion, same_source};

use crate::install::lease;
pub use removal::{MarketRemoval, MarketRemoveInput, MarketRemoved};
pub(super) use removal::{Plan, remove};

use super::kinds::{self, Health};
use super::package::{self, Package, PackageKind};
use super::preview;
use super::sign::Identity;
use super::sources::{self, Entry};
use super::store::{self, Made, PackageEvent, PackageMachine, Previous};
use chausar_kernel::{Code, Ctx, Error, NewEvent, Result};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketInstall {
    pub kind: PackageKind,
    pub id: String,
    /// The source it was shown from. Chausar's own catalogue when left out.
    #[serde(default)]
    pub source: Option<String>,
    /// The hash on the page the owner agreed to. Anything changed since is asked again.
    pub content: String,
    /// Answers an MCP server needs (tokens, folders), by name. Secrets go to the vault.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

/// A step still to take before it works, in order.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketStep {
    /// connect | sign_in | program | ai | publish | start
    pub action: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketInstalled {
    pub installation: String,
    pub kind: PackageKind,
    pub id: String,
    pub version: String,
    pub title: String,
    pub items: Vec<Made>,
    /// Available once installation finishes. Review this copy before removing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<MarketRemoval>,
    /// Dependencies installed along with it.
    pub with: Vec<String>,
    pub steps: Vec<MarketStep>,
    pub health: Health,
    /// What changed to keep it safe or to keep your own edits, in plain words.
    pub notes: Vec<String>,
    /// The version before the last update, to go back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

/// What a yes to install covers: every file of every package that would be installed, in order.
/// One package alone keeps its own hash, so a page and an install agree as before.
pub fn plan_hash(plan: &[&Entry]) -> String {
    match plan {
        [one] => one.package().map(|p| p.hash.clone()).unwrap_or_default(),
        all => {
            if all.last().is_some_and(|x| x.kind == PackageKind::Mcp) {
                let reviewed: Vec<_> =
                    all.iter().map(|x| json!([x.source.id, x.identity, x.hash()])).collect();
                return package::sha256(&json!(reviewed).to_string());
            }
            let mut text = String::new();
            for x in all {
                let hash = x.package().map(|p| p.hash.as_str()).unwrap_or_default();
                text.push_str(&format!("{}/{} {} {hash}\n", x.kind.as_str(), x.id, x.version));
            }
            package::sha256(&text)
        }
    }
}

/// The packages to install, dependencies first, each checked.
pub fn order<'a>(all: &'a [Entry], first: &'a Entry, installed: &[store::Row]) -> Result<Vec<&'a Entry>> {
    let mut out: Vec<&Entry> = vec![];
    fn visit<'a>(
        all: &'a [Entry],
        e: &'a Entry,
        installed: &[store::Row],
        seen: &mut Vec<String>,
        out: &mut Vec<&'a Entry>,
    ) -> Result<()> {
        let key = format!("{}/{}", e.kind.as_str(), e.id);
        if seen.contains(&key) {
            return Err(Error::invalid(format!("{key} needs itself through its dependencies.")));
        }
        seen.push(key);
        let p = e.package().ok_or_else(|| Error::invalid("Only packages from files have dependencies."))?;
        for dep in &p.manifest.needs.packages {
            let (k, id) = dep.split_once('/').unwrap_or_default();
            // Companion apps have a single review and only bring leaf skills from
            // the same source. A nested app must go through its own setup.
            if e.kind == PackageKind::Mcp {
                let skill = sources::pick(all, PackageKind::Skill, id, Some(&e.source.id))?;
                if k != "skill"
                    || !skill.package().is_some_and(|s| s.manifest.needs.packages.is_empty())
                    || seen.len() != 1
                {
                    return Err(Error::invalid("Review this app and its skills separately."));
                }
                if !out.iter().any(|x| x.kind == skill.kind && x.id == skill.id) {
                    out.push(skill);
                }
                continue;
            }
            // Keep an agent's skill in the reviewed plan even when we can reuse its
            // installation. Its files still determine what the new agent may read.
            let have = installed.iter().any(|r| r.kind == k && r.package_id == id);
            if (have && !(e.kind == PackageKind::Agent && k == "skill"))
                || out.iter().any(|x| x.kind.as_str() == k && x.id == id)
            {
                continue;
            }
            let kind =
                PackageKind::parse(k).ok_or_else(|| Error::invalid(format!("{dep} is not a package.")))?;
            let d = sources::pick(all, kind, id, Some(&e.source.id))
                .or_else(|_| sources::pick(all, kind, id, None))?;
            if !kind.from_files() {
                return Err(Error::missing("package", format!("Add {} first.", d.title)));
            }
            if have {
                out.push(d);
            } else {
                visit(all, d, installed, seen, out)?;
            }
        }
        seen.pop();
        out.push(e);
        Ok(())
    }
    visit(all, first, installed, &mut vec![], &mut out)?;
    Ok(out)
}

pub async fn install(c: &Ctx, i: MarketInstall) -> Result<MarketInstalled> {
    let _lease = lease::packages(c)?;
    let ws = c.workspace()?.to_string();
    let o = super::hands(c);
    let (all, _) = sources::all(c).await?;
    let e = sources::pick(&all, i.kind, &i.id, i.source.as_deref())?;
    if e.package().is_none_or(|p| p.manifest.kind == PackageKind::Playbook) {
        return Err(Error::invalid(format!("{} is added through its own steps, not as a package.", e.title)));
    }
    let here = preview::here(c, &all).await?;
    let existing = here.installed.iter().find(|r| r.kind == e.kind.as_str() && r.package_id == e.id);
    if existing.is_some() && e.kind != PackageKind::Agent {
        return Err(template::already(e));
    }
    let plan = order(&all, e, &here.installed)?;
    // The yes covers every file of every part. What is installed is this copy, read once and
    // compared here; a part changed at its source since the question installs nothing.
    let whole = plan_hash(&plan);
    if whole != i.content {
        return Err(Error::conflict(
            "This package, or something it brings with it, changed since you looked at it.",
        )
        .recovery("Open it again and agree to what it shows now.")
        .data(json!({"content": whole})));
    }
    if let Some(row) = existing {
        return template::reopen(c, e, row).await;
    }
    // Every package in the plan is checked before anything is made.
    let owner = preview::owner_names(c).await;
    for x in &plan {
        let pinned = c.read(|db| store::pinned_key(db, &ws, &x.publisher.id))?;
        let (_, mut blocked) = preview::problems(x, &owner, pinned.as_deref());
        if let Some(xp) = x.package() {
            let (_, more) = super::powers::powers(&c.k, xp);
            blocked.extend(more.into_iter().filter(|f| f.blocks).map(|f| f.text));
        }
        if !blocked.is_empty() {
            return Err(Error::new(
                Code::Denied,
                format!("{} cannot be installed: {}", x.title, blocked.join(" ")),
            )
            .recovery("Nothing was changed.")
            .data(json!({"blocked": blocked, "package": format!("{}/{}", x.kind.as_str(), x.id)})));
        }
        for conn in x.package().map(|p| p.manifest.needs.connectors.clone()).unwrap_or_default() {
            if !here.connectors.contains_key(&conn) {
                return Err(Error::missing(
                    "connector",
                    format!("{} needs {conn}, which this Chausar cannot connect to.", x.title),
                ));
            }
        }
        if let Some(Ok(s)) =
            x.package().filter(|p| p.manifest.kind == PackageKind::Mcp).map(super::content::server)
        {
            if (x.kind != e.kind || x.id != e.id) && !s.values.is_empty() {
                return Err(Error::missing(
                    "package",
                    format!("Set up {} separately before installing this package.", x.title),
                ));
            }
            let missing: Vec<&str> = s
                .values
                .iter()
                .filter(|v| i.values.get(&v.name).is_none_or(|t| t.trim().is_empty()))
                .map(|v| v.name.as_str())
                .collect();
            if !missing.is_empty() && x.id == e.id {
                return Err(Error::missing("values", "Fill in what the server needs first.")
                    .data(json!({"need": "values", "missing": missing})));
            }
        }
    }
    let paired = e.kind == PackageKind::Mcp && plan.len() > 1;
    let template::Reserved { fresh, kept } = template::reserve(c, &o, &plan, &here.installed, paired).await?;
    let mut done: Vec<(String, Vec<Made>)> = vec![];
    let mut skills = BTreeMap::new();
    for k in &kept {
        skills.insert(k.package.clone(), k.item.clone());
    }
    let main = fresh.last().expect("main package").1.clone();
    let with = fresh.iter().take(fresh.len() - 1).map(|(_, id)| id);
    let mut result = Ok(());
    for (x, rid) in &fresh {
        let xp = x.package().expect("checked above");
        let values = if rid == &main { i.values.clone() } else { BTreeMap::new() };
        let made = if paired {
            paired::make(&o, xp, rid, &main, &values).await
        } else {
            kinds::make(&o, xp, &values).await
        };
        match made {
            Ok(mut made) => {
                if x.kind == PackageKind::Skill {
                    skills.insert(format!("skill/{}", x.id), made[0].clone());
                }
                if x.kind == PackageKind::Agent {
                    result = template::assign(&o, xp, &mut made, &skills, &kept).await;
                }
                done.push((rid.clone(), made));
                if result.is_err() {
                    break;
                }
            }
            Err(err) => {
                result = Err(err);
                break;
            }
        }
    }
    let result = result.and_then(|()| c.write(|tx| {
        for skill in &kept {
            skill.check(tx, &ws)?;
        }
        for (rid, made) in &done {
            tx.execute("UPDATE market_packages SET items=? WHERE id=?", params![serde_json::to_string(made)?, rid])?;
            tx.advance::<PackageMachine>(rid, PackageEvent::Finish, None)?;
        }
        for dep in with.chain(kept.iter().map(|k| &k.installation)) {
            let raw: String = tx.query_row("SELECT needed_by FROM market_packages WHERE id=?", [dep], |r| r.get(0))?;
            let mut by: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
            by.push(main.clone());
            tx.execute("UPDATE market_packages SET needed_by=? WHERE id=?", params![serde_json::to_string(&by)?, dep])?;
        }
        for x in &plan {
            if let Identity::Signed { key, .. } = &x.identity {
                tx.execute(
                    "INSERT OR IGNORE INTO market_keys(workspace_id, publisher_id, key, name, first_seen) VALUES (?,?,?,?,?)",
                    params![ws, x.publisher.id, key, x.publisher.name, tx.now],
                )?;
            }
        }
        tx.emit(NewEvent::new(&ws, "market", "installed", &main, json!({"kind": e.kind, "id": e.id})))?;
        Ok(())
    }));
    if let Err(err) = result {
        if paired {
            return Err(paired::abort(&o, &main, err).await);
        }
        let mut left = vec![];
        for (_, made) in done.iter().rev() {
            for m in made.iter().rev() {
                if let Err(e2) = kinds::take_away(&o, m, true).await {
                    left.push(format!("{} {}: {}", m.kind, m.id, e2.message));
                }
            }
        }
        for (_, rid) in &fresh {
            c.write(|tx| {
                tx.execute(
                    "UPDATE market_packages SET items='[]', error=? WHERE id=?",
                    params![err.message, rid],
                )?;
                tx.advance::<PackageMachine>(rid, PackageEvent::Fail, Some(&err.message))?;
                Ok(())
            })?;
        }
        let tail = if left.is_empty() {
            "Nothing was left behind.".to_string()
        } else {
            format!("These could not be taken away again: {}.", left.join("; "))
        };
        return Err(Error {
            message: format!("{} was not installed: {} {tail}", e.title, err.message),
            ..err
        });
    }
    view(c, &main, vec![]).await
}

/// The installed package with its next steps and health.
pub async fn view(c: &Ctx, id: &str, notes: Vec<String>) -> Result<MarketInstalled> {
    let plan = Plan::read(c, id).await?;
    let with = plan.linked().map(|r| r.title.clone()).collect();
    let mut steps = vec![];
    if plan.row.kind == "mcp" && plan.row.state == "installed" {
        for skill in plan.linked().filter(|r| r.kind == "skill") {
            if let [item] = skill.items.as_slice() {
                let health = kinds::part_health(c, item, false).await;
                steps.push(MarketStep {
                    action: "open".into(),
                    label: format!("Review the skill {title}", title = skill.title),
                    target: Some(item.id.clone()),
                    done: health.state == kinds::HealthState::Working,
                });
            }
        }
    }
    let row = plan.row;
    let removal = (row.state == "installed").then_some(plan.review);
    if matches!(c.actor, chausar_kernel::Actor::Person { .. }) {
        for m in row.items.iter().filter(|m| m.kind == "agent") {
            c.call("agents.get", json!({"id": m.id})).await?;
        }
    }
    let (all, _) = sources::all(c).await?;
    let here = preview::here(c, &all).await?;
    let p = package::parse(row.files.clone())?;
    for conn in &super::connectors(&p, &row, &here) {
        let name = here.connectors.get(conn).cloned().unwrap_or_else(|| conn.clone());
        steps.push(MarketStep {
            action: "connect".into(),
            label: format!("Connect {name}"),
            target: Some(conn.clone()),
            done: here.connected.contains_key(conn),
        });
    }
    let health = super::health(c, &row, &here).await;
    if p.manifest.kind == PackageKind::Mcp {
        // Offer only the step that is possible now. In particular, don't mark
        // sign-in done on an unavailable server or start a disabled one.
        if let Some(next) = &health.next
            && matches!(next.action.as_str(), "sign_in" | "start" | "open")
        {
            steps.push(MarketStep {
                action: next.action.clone(),
                label: if next.action == "start" {
                    "Start it and list its tools".into()
                } else {
                    next.label.clone()
                },
                target: next.target.clone(),
                done: false,
            });
        }
    }
    if p.manifest.needs.ai {
        steps.push(MarketStep {
            action: "ai".into(),
            label: "Connect an AI".into(),
            target: None,
            done: here.ai != Some(false),
        });
    }
    if p.manifest.kind == PackageKind::Workflow {
        let live = match row.items.first() {
            Some(m) => c
                .call("workflows.get", json!({"id": m.id}))
                .await
                .map(|w| !w["live_version"].is_null())
                .unwrap_or(false),
            None => false,
        };
        steps.push(MarketStep {
            action: "publish".into(),
            label: "Look it over and publish it".into(),
            target: row.items.first().map(|m| m.id.clone()),
            done: live,
        });
    }
    Ok(MarketInstalled {
        removal,
        health,
        installation: row.id,
        kind: p.manifest.kind,
        id: row.package_id,
        version: row.version,
        title: row.title,
        previous: row.previous.map(|p| p.version),
        items: row.items,
        with,
        steps,
        notes,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketUpdateInput {
    pub installation: String,
    /// The new version's hash, as shown.
    pub content: String,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

/// Change an installation to `new`, keeping what it was for going back.
async fn switch(
    c: &Ctx,
    row: &store::Row,
    new: &Package,
    values: &BTreeMap<String, String>,
    what: &str,
) -> Result<MarketInstalled> {
    let ws = c.workspace()?.to_string();
    let o = super::hands(c);
    let old = package::parse(row.files.clone())?;
    let (items, notes) = match super::companions::change_draft(&o, row, new).await? {
        Some(items) => (items, vec![]),
        None => kinds::change(&o, &row.items, &old, new, values).await?,
    };
    let prev = Previous { version: row.version.clone(), hash: row.hash.clone(), files: row.files.clone() };
    c.write(|tx| {
        tx.execute(
            "UPDATE market_packages SET version=?, title=?, hash=?, files=?, items=?, previous=?, error=NULL, updated_at=? WHERE id=?",
            params![new.manifest.version, new.manifest.title, new.hash, serde_json::to_string(&new.files)?, serde_json::to_string(&items)?, serde_json::to_string(&prev)?, tx.now, row.id],
        )?;
        tx.emit(NewEvent::new(&ws, "market", what, &row.id, json!({"from": row.version, "to": new.manifest.version})))?;
        Ok(())
    })?;
    view(c, &row.id, notes).await
}

pub async fn update(c: &Ctx, i: MarketUpdateInput) -> Result<MarketInstalled> {
    let _lease = lease::packages(c)?;
    let ws = c.workspace()?.to_string();
    let row = c.read(|db| store::installed(db, &ws, &i.installation))?;
    let kind = PackageKind::parse(&row.kind).ok_or_else(|| Error::internal("unknown kind"))?;
    let (all, _) = sources::all(c).await?;
    let e = sources::pick(&all, kind, &row.package_id, row.source["id"].as_str())?;
    let p = e.package().ok_or_else(|| Error::internal("not a package"))?;
    if !package::newer(&p.manifest.version, &row.version) {
        return Err(Error::conflict("There is no newer version.").recovery("It is already up to date."));
    }
    let reviewed = super::companions::update_hash(e, &all)?;
    if reviewed != i.content {
        return Err(Error::conflict("The new version changed since you looked at it.")
            .recovery("Open it again and agree to what it shows now.")
            .data(json!({"content": reviewed})));
    }
    if row.publisher["id"] != p.manifest.publisher.id.as_str()
        || row.publisher["key"].as_str() != e.identity.key()
    {
        return Err(Error::new(Code::Denied, format!("This update is not from {}, who made the version you have.", row.publisher["name"].as_str().unwrap_or("its publisher")))
            .recovery("Keep the version you have. If the publisher really changed, remove it and install the new one after reading its page."));
    }
    if kind == PackageKind::Skill && !super::companions::intact(c, &row, e)? {
        return Err(Error::conflict(super::companions::CHANGED));
    }
    let owner = preview::owner_names(c).await;
    let pinned = c.read(|db| store::pinned_key(db, &ws, &p.manifest.publisher.id))?;
    let (_, mut blocked) = preview::problems(e, &owner, pinned.as_deref());
    blocked.extend(super::powers::powers(&c.k, p).1.into_iter().filter(|f| f.blocks).map(|f| f.text));
    if !blocked.is_empty() {
        return Err(Error::new(
            Code::Denied,
            format!("This version cannot be installed: {}", blocked.join(" ")),
        )
        .recovery("Keep the version you have."));
    }
    let here = preview::here(c, &all).await?;
    let mut guarded = c.clone();
    if kind == PackageKind::Mcp {
        guarded = super::companions::check_update(c, &row, e, &all, &here).await?;
    }
    for dep in &p.manifest.needs.packages {
        let (k, id) = dep.split_once('/').unwrap_or_default();
        if !here.installed.iter().any(|r| r.kind == k && r.package_id == id) {
            return Err(Error::missing(
                "package",
                format!("This version also needs {dep}. Install it first."),
            ));
        }
    }
    c.read(|db| super::community::current(db, &e.source.id, p))?;
    switch(&guarded, &row, p, &i.values, "updated").await
}

pub async fn rollback(c: &Ctx, installation: &str) -> Result<MarketInstalled> {
    let _lease = lease::packages(c)?;
    let ws = c.workspace()?.to_string();
    let row = c.read(|db| store::installed(db, &ws, installation))?;
    let prev =
        row.previous.clone().ok_or_else(|| Error::conflict("There is no earlier version to go back to."))?;
    let p = package::parse(prev.files)?;
    switch(c, &row, &p, &BTreeMap::new(), "rolled_back").await
}
