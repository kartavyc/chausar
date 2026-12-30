//! The marketplace's operations, `market.*`. Looking is reading; installing an agent or anything
//! else that gains powers is Admin, so an agent always has to ask the owner, and the yes covers
//! exactly the files that were shown (their hash is the call's `content`).

use super::life::{
    self, MarketInstall, MarketInstalled, MarketRemoveInput, MarketRemoved, MarketUpdateInput,
};
use super::package::PackageKind;
use super::preview::{self, MarketDetail, MarketListing};
use super::share::{
    self, MarketExport, MarketExported, MarketIdentityMake, MarketImport, MarketImported, MarketSourceAdd,
};
use super::{powers, sources, store};
use chausar_kernel::{ById, Ctx, DONE, Done, Effect, Error, Facts, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MarketSearch {
    /// Words to look for in names, summaries and categories.
    pub query: Option<String>,
    pub kind: Option<PackageKind>,
    pub category: Option<String>,
    /// Only what is installed.
    pub installed: bool,
    /// Only installed packages with a newer version.
    pub updates: bool,
    /// Only what fits this business.
    pub fits: bool,
    /// Only from this source.
    pub source: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketCount {
    pub name: String,
    pub count: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketFound {
    pub items: Vec<MarketListing>,
    /// How many of each kind match the other filters.
    pub kinds: Vec<MarketCount>,
    pub categories: Vec<MarketCount>,
    /// Sources that could not be read, in plain words.
    pub problems: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketGet {
    pub kind: PackageKind,
    pub id: String,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketInstallation {
    pub installation: String,
}

fn words_match(l: &MarketListing, q: &str) -> bool {
    let mut hay =
        format!("{} {} {} {} {} {}", l.title, l.summary, l.category, l.kind.as_str(), l.id, l.publisher.name)
            .to_lowercase();
    if let Some(app) = &l.app_review {
        for skill in &app.skills {
            for text in [&skill.id, &skill.title, &skill.summary].into_iter().chain(&skill.description) {
                hay.push(' ');
                hay.push_str(&text.to_lowercase());
            }
        }
    }
    q.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

// Restore only the owner's installed views. Snapshots must never enter discovery,
// dependency resolution, a public preview or a fresh installation.
fn installed_copies(c: &Ctx, entries: &mut Vec<sources::Entry>) -> Result<()> {
    super::community::include_copies(c, entries)?;
    if !matches!(c.actor, chausar_kernel::Actor::Owner) {
        return Ok(());
    }
    let ws = c.workspace()?;
    for row in c.read(|db| store::live(db, ws))? {
        let Some(id) = row.source["id"].as_str() else { continue };
        if row.state != "installed"
            || id.starts_with("shared-")
            || entries
                .iter()
                .any(|e| e.kind.as_str() == row.kind && e.id == row.package_id && e.source.id == id)
        {
            continue;
        }
        let Ok(p) = super::package::parse(row.files) else { continue };
        if p.hash != row.hash || p.manifest.kind.as_str() != row.kind || p.manifest.id != row.package_id {
            continue;
        }
        entries.push(sources::Entry::from_package(
            p,
            sources::SourceRef {
                id: id.to_owned(),
                title: row.source["title"].as_str().unwrap_or(id).into(),
                kind: "installed".into(),
                organisation: false,
            },
        ));
    }
    Ok(())
}

pub async fn search(c: &Ctx, i: MarketSearch) -> Result<MarketFound> {
    let (mut all, problems) = sources::all(c).await?;
    if i.installed {
        installed_copies(c, &mut all)?;
    }
    let here = preview::here(c, &all).await?;
    let mut rows = vec![];
    for e in &all {
        rows.push(preview::listing(c, e, &all, &here).await);
    }
    let keep = |l: &MarketListing, with_kind: bool, with_cat: bool| {
        i.query.as_deref().is_none_or(|q| words_match(l, q))
            && (!with_kind || i.kind.is_none_or(|k| l.kind == k))
            && (!with_cat || i.category.as_deref().is_none_or(|cat| l.category == cat))
            && (!i.installed || l.installed.is_some())
            && (!i.updates || l.update.is_some())
            && (!i.fits || l.fits.is_some())
            && i.source.as_deref().is_none_or(|s| l.source.id == s)
    };
    let count = |f: &dyn Fn(&MarketListing) -> String, with_kind: bool, with_cat: bool| {
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        for l in rows.iter().filter(|l| keep(l, with_kind, with_cat)) {
            *m.entry(f(l)).or_default() += 1;
        }
        m.into_iter().map(|(name, count)| MarketCount { name, count }).collect::<Vec<_>>()
    };
    let kinds = count(&|l| l.kind.as_str().to_string(), false, true);
    let categories = count(&|l| l.category.clone(), true, false);
    let mut items: Vec<MarketListing> = rows.iter().filter(|l| keep(l, true, true)).cloned().collect();
    // Updates and what fits first, then by kind and name.
    items.sort_by_key(|l| (l.update.is_none(), l.fits.is_none(), l.kind, l.title.to_lowercase()));
    Ok(MarketFound { items, kinds, categories, problems })
}

async fn get(c: &Ctx, i: MarketGet) -> Result<MarketDetail> {
    let (mut all, _) = sources::all(c).await?;
    if i.source.is_some() && sources::pick(&all, i.kind, &i.id, i.source.as_deref()).is_err() {
        installed_copies(c, &mut all)?;
    }
    let e = sources::pick(&all, i.kind, &i.id, i.source.as_deref())?;
    let here = preview::here(c, &all).await?;
    preview::detail(c, e, &all, &here).await
}

/// What a yes to installing covers: the hash of the files as they are now (never what the caller
/// says), and a sentence with every power, worst first.
async fn install_facts(c: Ctx, v: Value) -> Facts {
    let mut f = Facts::default();
    let Ok(i) = serde_json::from_value::<MarketInstall>(v) else { return f };
    let Ok((all, _)) = sources::all(&c).await else { return f };
    let Ok(e) = sources::pick(&all, i.kind, &i.id, i.source.as_deref()) else { return f };
    if e.package().is_none() {
        return f;
    }
    let Ok(here) = super::preview::here(&c, &all).await else { return f };
    let Ok(plan) = life::order(&all, e, &here.installed) else { return f };
    // The yes covers every part, and says every part with its own powers.
    f.content = Some(life::plan_hash(&plan));
    f.object_id = Some(format!("{}/{}", e.kind.as_str(), e.id));
    let mut said = vec![];
    for x in plan.iter().rev() {
        let Some(xp) = x.package() else { continue };
        let verb = if x.kind == e.kind && x.id == e.id { "Install" } else { "With it, install" };
        said.push(summary(verb, x.kind, &x.title, &x.source.title, &powers::powers(&c.k, xp).0));
    }
    f.summary = Some(said.join(" "));
    f
}

/// What a person reads before a yes to install: every part, dependencies first, each with what it
/// may do in the same words, and every file of every part whole, as its author wrote it.
async fn install_shows(c: Ctx, v: Value) -> Vec<chausar_kernel::shown::Shown> {
    use chausar_kernel::shown::Shown;
    let mut out = vec![];
    let Ok(i) = serde_json::from_value::<MarketInstall>(v) else { return out };
    let Ok((all, _)) = sources::all(&c).await else { return out };
    let Ok(e) = sources::pick(&all, i.kind, &i.id, i.source.as_deref()) else { return out };
    let Ok(here) = super::preview::here(&c, &all).await else { return out };
    let Ok(plan) = life::order(&all, e, &here.installed) else { return out };
    for x in &plan {
        let Some(xp) = x.package() else { continue };
        let main = x.kind == e.kind && x.id == e.id;
        out.push(Shown::new(
            if main { "Installs" } else { "Installs with it" },
            format!(
                "The {} \"{}\" {}, by {}, from {}.",
                x.kind.as_str(),
                x.title,
                x.version,
                x.publisher.name,
                x.source.title
            ),
        ));
        for p in powers::powers(&c.k, xp).0 {
            let tools = if p.tools.is_empty() { String::new() } else { format!(" ({})", p.tools.join(", ")) };
            out.push(Shown::new("It may", format!("{}{tools}", p.words)));
        }
        for (path, text) in &xp.files {
            out.push(super::yes::text(&x.id, path, text));
        }
    }
    out
}

fn summary(verb: &str, kind: PackageKind, title: &str, from: &str, p: &[powers::Power]) -> String {
    let may: Vec<String> = p.iter().map(|x| x.words.to_lowercase()).collect();
    let may = if may.is_empty() { String::new() } else { format!(" It may {}.", may.join("; ")) };
    format!("{verb} the {} \"{title}\" from {from}.{may}", kind.as_str())
}

async fn update_facts(c: Ctx, v: Value) -> Facts {
    let mut f = Facts::default();
    let Ok(i) = serde_json::from_value::<MarketUpdateInput>(v) else { return f };
    let Ok(ws) = c.workspace().map(str::to_string) else { return f };
    let Ok(row) = c.read(|db| store::get(db, &ws, &i.installation)) else { return f };
    let Some(kind) = PackageKind::parse(&row.kind) else { return f };
    let Ok((all, _)) = sources::all(&c).await else { return f };
    let Ok(e) = sources::pick(&all, kind, &row.package_id, row.source["id"].as_str()) else { return f };
    let Some(p) = e.package() else { return f };
    f.content = super::companions::update_hash(e, &all).ok();
    f.object_id = Some(row.id.clone());
    f.summary = Some(summary(
        &format!("Update to {}", p.manifest.version),
        kind,
        &row.title,
        &e.source.title,
        &powers::powers(&c.k, p).0,
    ));
    f
}

fn rollback_facts(c: Ctx, v: Value) -> Facts {
    let mut f = Facts::default();
    let Some(id) = v["installation"].as_str() else { return f };
    let Ok(ws) = c.workspace().map(str::to_string) else { return f };
    if let Ok(row) = c.read(|db| store::get(db, &ws, id)) {
        f.object_id = Some(row.id.clone());
        if let Some(p) = &row.previous {
            f.content = Some(p.hash.clone());
            f.summary = Some(format!("Put \"{}\" back to version {}", row.title, p.version));
        }
    }
    f
}

pub fn register(s: &mut Setup) {
    life::paired::register(s);
    let o = &mut s.ops;
    o.add(
        Op::read("market.search", "Look in the marketplace")
            .describe("Find agents, skills, MCP servers, connections, workflows, dashboards, creative tools and playbooks to add, from Chausar's own catalogue and the owner's sources. Says what is installed, what has an update and what fits this business, with why. Runs nothing.")
            .timeout(60),
        |c: Ctx, i: MarketSearch| async move { search(&c, i).await },
    );
    o.add(
        Op::read("market.get", "Look at one package")
            .describe("The full preview of one package: who made it and whether that is proven, what it may do worst first (worked out from its files), what it needs, what it costs, its files with their hashes, what would stop it installing, and what an update changes. Runs nothing.")
            .timeout(60),
        |c: Ctx, i: MarketGet| async move { get(&c, i).await },
    );
    o.add(
        Op::new(Effect::Admin, "market.install", "Install from the marketplace")
            .describe("Install a package and anything it depends on, exactly as previewed: give its `content` hash from market.get. Always asks the owner. Nothing is changed if anything fails.")
            .facts_in(install_facts)
            .shows_in(install_shows)
            .timeout(300),
        |c: Ctx, i: MarketInstall| async move { life::install(&c, i).await },
    );
    o.add(
        Op::read("market.installation", "One installed package")
            .describe("An installed package with what it made, the steps still to take and its health."),
        |c: Ctx, i: MarketInstallation| async move {
            life::view(&c, &i.installation, vec![]).await as Result<MarketInstalled>
        },
    );
    o.add(
        Op::read("market.installed", "What is installed from the marketplace")
            .describe("Everything installed, of every kind, with its health (working, needs you, broken), the next step and any update.")
            .timeout(60),
        |c: Ctx, i: MarketSearch| async move { search(&c, MarketSearch { installed: true, ..i }).await },
    );
    o.add(
        Op::new(Effect::Admin, "market.update", "Update an installed package")
            .describe("Move to the newer version from the same source and publisher, exactly as shown: give its `content` hash. Your own changes are kept or the update stops. Another publisher's version is refused.")
            .facts_in(update_facts)
            .shows_or(super::yes::update)
            .timeout(300),
        |c: Ctx, i: MarketUpdateInput| async move { life::update(&c, i).await },
    );
    o.add(
        Op::new(Effect::Admin, "market.rollback", "Go back to the version before")
            .describe("Put the version from before the last update back in place.")
            .facts_in(|c, v| async move { rollback_facts(c, v) })
            .shows_or(super::yes::rollback)
            .timeout(300),
        |c: Ctx, i: MarketInstallation| async move { life::rollback(&c, &i.installation).await },
    );
    o.add(
        Op::new(Effect::Delete, "market.remove", "Remove an installed package")
            .describe(
                "Take away what it made. Pass removal.revision from market.installation as expected_revision to remove only the reviewed copy. Says what stays. Refused while another installed package needs it.",
            )
            .facts_in(|c: Ctx, v: Value| async move {
                let mut f = Facts::default();
                if let Some(id) = v["installation"].as_str()
                    && let Ok(plan) = life::Plan::read(&c, id).await
                {
                    let r = plan.row;
                    f.content = Some(plan.review.revision);
                    f.object_id = Some(r.id.clone());
                    f.summary = Some(format!("Remove the {} \"{}\"", r.kind, r.title));
                }
                f
            })
            .shows_or(super::yes::remove)
            .timeout(300),
        |c: Ctx, i: MarketRemoveInput| async move { life::remove(&c, i).await as Result<MarketRemoved> },
    );
    o.add(
        Op::read("market.export_look", "See what sharing a business would put in the file")
            .describe("For a business playbook you installed: every file as you have it now, your changes line by line, what stays here and why, and what was found in your changes that must not leave. Nothing is written.")
            .ui_only(),
        |c: Ctx, i: MarketExport| async move {
            let id = i.installation.ok_or_else(|| Error::invalid("Say which business to look at."))?;
            Ok(super::custom::look(&c, &id, &i.not_about).await?.1) as Result<super::custom::MarketExportLook>
        },
    );
    o.add(
        Op::read("market.export", "Share as a file")
            .describe("An installed package as it was installed, or one of your own agents, skills, workflows or dashboards as a new package, as one file. Signed with your own key when you made one. No secrets, memories or conversations.")
            .ui_only(),
        |c: Ctx, i: MarketExport| async move { share::export(&c, i).await as Result<MarketExported> },
    );
    o.add(
        Op::write("market.import", "Bring in a package file")
            .describe(
                "Keep a package from a file under Imported, to look at and install. Nothing is installed.",
            )
            .ui_only(),
        |c: Ctx, i: MarketImport| async move { share::import(&c, i) as Result<MarketImported> },
    );
    o.add(
        Op::read("market.sources", "Where packages come from").ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| store::sources(db, &ws))
        },
    );
    o.add(
        Op::new(Effect::Admin, "market.source_add", "Add a source of packages")
            .describe("A folder (also a shared one) or your organisation's https address. An address is read now and when you ask again, never by itself.")
            .ui_only()
            .timeout(60),
        |c: Ctx, i: MarketSourceAdd| async move { share::source_add(&c, i).await },
    );
    o.add(
        Op::new(Effect::Fetch, "market.source_refresh", "Read a source again")
            .ui_only()
            .owner_only()
            .timeout(60),
        |c: Ctx, i: ById| async move { share::source_refresh(&c, &i.id).await },
    );
    o.add(
        Op::new(Effect::Admin, "market.source_remove", "Remove a source").ui_only(),
        |c: Ctx, i: ById| async move {
            share::source_remove(&c, &i.id)?;
            Ok::<Done, Error>(DONE)
        },
    );
    o.add(
        Op::read("market.identity", "Your name for sharing").ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| store::identity(db, &ws))
        },
    );
    o.add(
        Op::new(Effect::Admin, "market.identity_make", "Make a key for sharing")
            .describe("A key that signs what you share, so others can tell it is yours and unchanged.")
            .ui_only(),
        |c: Ctx, i: MarketIdentityMake| async move { share::identity_make(&c, i) },
    );
}
