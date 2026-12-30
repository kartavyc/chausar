//! The marketplace catalogue: one place to find and add anything Chausar can take on, whatever
//! kind it is and wherever it comes from. Packages are text with a hash per file; a publisher may
//! sign one; a preview is worked out from the files themselves; installing goes through each
//! part's own operation and takes everything away again if any part fails.
//!
//! Sources: the catalogue in `catalog/` that is built into Chausar, folders and organisation
//! addresses the owner adds, files they import, and what Chausar already knows how to add (its
//! connectors, content tools and the playbooks folder). Nothing is fetched unless the owner added
//! that address. Read `docs/handover/market-catalogue.md`.

mod agent_template;
pub mod community;
mod companions;
pub mod content;
pub mod custom;
pub mod guard;
pub mod kinds;
pub mod life;
pub mod ops;
pub mod package;
pub mod powers;
pub mod preview;
mod refresh;
mod repository;
pub mod share;
pub mod shipped;
pub mod sign;
pub mod sources;
pub mod store;
mod suggest;
mod tables;
pub mod yes;

use chausar_kernel::{Actor, Ctx, Migration, Setup};
use kinds::{Health, HealthState};

pub fn migrations() -> Vec<Migration> {
    let mut list = store::migrations();
    list.extend(community::MIGRATIONS);
    list.push(Migration { module: "market_catalog", version: 4, sql: include_str!("refresh.sql") });
    list
}

pub fn register(s: &mut Setup) {
    s.machine::<store::PackageMachine>();
    community::register(s);
    ops::register(s);
    repository::register(s);
    suggest::register(s);
}

/// Who the parts are made as. The owner, or someone acting under the owner's yes to this exact
/// package (the kernel compared its hash when the yes was used), makes them as the owner; anyone
/// else as themselves, so each part asks again.
pub(crate) fn hands(c: &Ctx) -> Ctx {
    match c.actor {
        Actor::Owner => c.clone(),
        _ if c.approval().is_some() && matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) => {
            c.clone().with_actor(Actor::Owner)
        }
        _ => c.clone(),
    }
}

/// An agent's setup includes the apps its installed skills need. Read the installed
/// manifests, not a newer release the owner hasn't chosen yet.
fn connectors(p: &package::Package, row: &store::Row, here: &preview::Here) -> Vec<String> {
    let mut apps = p.manifest.needs.connectors.clone();
    if p.manifest.kind == package::PackageKind::Agent {
        for dep in &here.installed {
            if dep.kind == "skill"
                && dep.state == "installed"
                && dep.needed_by.contains(&row.id)
                && let Ok(skill) = package::parse(dep.files.clone())
            {
                apps.extend(skill.manifest.needs.connectors);
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    apps.retain(|id| seen.insert(id.clone()));
    apps
}

/// How an installed package is doing, from its parts and what it needs, worst first.
pub async fn health(c: &Ctx, row: &store::Row, h: &preview::Here) -> Health {
    if row.state == "installing" {
        return kinds::needs("Still being added.", "Open it", "open", Some(row.id.clone()));
    }
    let p = package::parse(row.files.clone()).ok();
    let oauth = p
        .as_ref()
        .filter(|p| p.manifest.kind == package::PackageKind::Mcp)
        .and_then(|p| content::server(p).ok())
        .is_some_and(|s| s.sign_in == "oauth");
    let mut parts = vec![];
    for m in &row.items {
        parts.push(kinds::part_health(c, m, oauth).await);
    }
    if let Some(b) = parts.iter().find(|p| p.state == HealthState::Broken) {
        return b.clone();
    }
    if let Some(p) = &p {
        for id in &connectors(p, row, h) {
            if !h.connected.contains_key(id) {
                let name = h.connectors.get(id).cloned().unwrap_or_else(|| id.clone());
                return kinds::needs(
                    &format!("Waiting for {name} to be connected."),
                    &format!("Connect {name}"),
                    "connect",
                    Some(id.clone()),
                );
            }
        }
        if p.manifest.kind == package::PackageKind::Mcp {
            for prog in &p.manifest.needs.programs {
                let Some(path) = std::env::var_os("PATH") else { continue };
                if !std::env::split_paths(&path).any(|d| d.join(prog).is_file()) {
                    return kinds::needs(
                        &format!("{prog} is not on this computer."),
                        &format!("Install {prog}"),
                        "program",
                        Some(prog.clone()),
                    );
                }
            }
        }
    }
    if let Some(n) = parts.iter().find(|p| p.state == HealthState::NeedsYou) {
        return n.clone();
    }
    if p.as_ref().is_some_and(|p| p.manifest.needs.ai) && h.ai == Some(false) {
        return kinds::needs("It needs an AI to work.", "Connect an AI", "ai", None);
    }
    parts.into_iter().next().unwrap_or_else(|| kinds::working("Installed."))
}
