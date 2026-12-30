//! What the marketplace shows about a package: a row in a list, and the full page that is the
//! preview the owner agrees to. Looking runs nothing (rule 5).

use super::guard::{self, Finding};
use super::kinds::{self, Health};
use super::package::{self, PackageKind};
use super::powers::{self, Power};
use super::sign::Identity;
use super::sources::{Body, Entry, SourceRef};
use super::store;
use chausar_kernel::{Ctx, Effect, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketInstalledRef {
    /// The installation: a market package id, a playbook installation, a connection or a tool name.
    pub installation: String,
    pub version: String,
    pub health: Health,
}

/// One row in the marketplace.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketListing {
    pub kind: PackageKind,
    pub id: String,
    pub version: String,
    pub title: String,
    pub summary: String,
    pub category: String,
    pub publisher: package::Publisher,
    pub identity: Identity,
    pub source: SourceRef,
    pub licence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<MarketInstalledRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub companion_skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_review: Option<super::companions::MarketAppReview>,
    /// A newer version from the same source and publisher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
    /// Why it fits this business, from what the workspace really has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fits: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketNeed {
    /// connector | program | ai | package | value
    pub kind: String,
    pub id: String,
    pub title: String,
    /// Already in place.
    pub ready: bool,
    pub words: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketFile {
    pub path: String,
    pub sha256: String,
    pub bytes: usize,
}

/// Something installed along with the package, shown as fully as the package itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketPart {
    pub kind: PackageKind,
    pub id: String,
    pub title: String,
    pub version: String,
    pub summary: String,
    pub publisher: String,
    pub identity: Identity,
    /// Where it comes from.
    pub source: String,
    /// What it may do, worst first, worked out from its own files, in the same words as the package's.
    pub powers: Vec<Power>,
    pub findings: Vec<Finding>,
    pub files: Vec<MarketFile>,
}

/// A question asked when it is installed: an MCP server's values, or a playbook's settings.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketValue {
    pub name: String,
    pub question: String,
    pub secret: bool,
    /// The answer used unless the owner gives another: a playbook setting the owner may change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// For a playbook setting: text, money, integer, percent, select, boolean, connection and so on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

/// The whole page about one package: what is shown is what is installed.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketDetail {
    #[serde(flatten)]
    pub listing: MarketListing,
    /// Exact instructions supplied with a built-in skill. Never includes workspace edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_md: Option<String>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// What it may do, worst first, worked out from its files.
    pub powers: Vec<Power>,
    pub needs: Vec<MarketNeed>,
    /// What it costs, in words.
    pub cost: String,
    pub changes: Vec<package::Change>,
    pub files: Vec<MarketFile>,
    /// What else is installed with it, dependencies first, each with its own powers.
    #[serde(default)]
    pub parts: Vec<MarketPart>,
    /// Everything the installation as a whole may do afterwards: this package and every part.
    #[serde(default)]
    pub total: Vec<Power>,
    /// The package's hash: send it back to install exactly this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    pub findings: Vec<Finding>,
    /// Why it cannot be installed now; empty when it can.
    pub blocked: Vec<String>,
    /// What stays when it is removed.
    pub stays: String,
    /// market | connect | playbook | content: whose steps install it.
    pub install_via: String,
    pub values: Vec<MarketValue>,
    /// For an installed package with an update: what the new version changes, and powers it adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_changes: Option<MarketUpdate>,
    /// The connector card, tool, agent template or playbook files behind it.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub about: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MarketUpdate {
    pub from: String,
    pub to: String,
    pub changes: Vec<package::Change>,
    /// Powers the new version has that the installed one did not.
    pub new_powers: Vec<Power>,
    /// The new version's hash: send it back to update to exactly this.
    pub content: String,
    pub publisher_changed: bool,
}

/// What the workspace really has, for "fits" and needs.
pub struct Here {
    pub connected: BTreeMap<String, String>,
    pub connectors: BTreeMap<String, String>,
    pub records: BTreeMap<String, u64>,
    pub playbooks: BTreeMap<String, (String, String, String)>,
    pub ai: Option<bool>,
    pub installed: Vec<store::Row>,
    pub tools: BTreeMap<String, bool>,
}

/// A connection attached to one customer must not satisfy requirements
/// for the whole workspace. Prefer a usable account over an unfinished
/// attempt to add a second one. Never infer an identity from a state alone.
fn workspace_account(card: &Value) -> Option<&Value> {
    card["connections"]
        .as_array()?
        .iter()
        .filter(|x| x["state"] != "removed" && x["orphaned"] == false && x["belongs_to"].is_null())
        .min_by_key(|x| !ready_account(x))
}

fn ready_account(account: &Value) -> bool {
    account["state"] == "ready" && account["account"].as_str().is_some_and(|name| !name.trim().is_empty())
}

pub async fn here(c: &Ctx, entries: &[Entry]) -> Result<Here> {
    let ws = c.workspace()?.to_string();
    let mut h = Here {
        connected: BTreeMap::new(),
        connectors: BTreeMap::new(),
        records: BTreeMap::new(),
        playbooks: BTreeMap::new(),
        ai: None,
        installed: c.read(|db| store::live(db, &ws))?,
        tools: BTreeMap::new(),
    };
    for e in entries {
        match &e.body {
            Body::Connector(card) => {
                h.connectors.insert(e.id.clone(), e.title.clone());
                if let Some(conn) = workspace_account(card).filter(|x| ready_account(x)) {
                    h.connected.insert(e.id.clone(), conn["id"].as_str().unwrap_or_default().to_string());
                }
            }
            Body::Tool(t) => {
                h.tools.insert(e.id.clone(), t["installed"] == true);
            }
            _ => {}
        }
    }
    let mut types = BTreeSet::new();
    for e in entries {
        if let Some(p) = e.package() {
            for f in &p.manifest.fits {
                if let package::Fit::Records(t) = f {
                    types.insert(t.clone());
                }
            }
        }
    }
    for t in types {
        if let Ok(v) = c.call("objects.query", json!({"type": t, "limit": 1})).await {
            h.records.insert(t, v["total"].as_u64().unwrap_or(0));
        }
    }
    if let Ok(v) = c.call("playbooks.installed", json!({})).await {
        for i in v["installations"].as_array().into_iter().flatten() {
            let s = |k: &str| i[k].as_str().unwrap_or_default().to_string();
            if s("state") != "removed" {
                let key = i["shared_source"].as_str().map(str::to_owned).unwrap_or_else(|| s("playbook"));
                h.playbooks.insert(key, (s("installation"), s("version"), s("state")));
            }
        }
    }
    h.ai = match c.call("providers.list", json!({})).await {
        Ok(v) => {
            Some(v.as_array().into_iter().flatten().any(|p| p["connected"] == true && p["state"] == "ready"))
        }
        Err(_) => None,
    };
    Ok(h)
}

fn fits(e: &Entry, h: &Here) -> Option<String> {
    let p = e.package()?;
    for f in &p.manifest.fits {
        match f {
            package::Fit::Connector(id) if h.connected.contains_key(id) => {
                return Some(format!(
                    "Works with your {} account.",
                    h.connectors.get(id).cloned().unwrap_or_else(|| id.clone())
                ));
            }
            package::Fit::Records(t) if h.records.get(t).copied().unwrap_or(0) > 0 => {
                let n = h.records[t];
                return Some(format!("You keep {n} {t} record{}.", if n == 1 { "" } else { "s" }));
            }
            package::Fit::Playbook(id) if h.playbooks.contains_key(id) => {
                return Some(format!("Goes with the {id} playbook you run."));
            }
            _ => {}
        }
    }
    None
}

async fn installed(c: &Ctx, e: &Entry, h: &Here) -> Option<MarketInstalledRef> {
    match &e.body {
        Body::Files(_) if e.kind == PackageKind::Playbook && e.source.id.starts_with("shared-") => {
            let (inst, version, state) = h.playbooks.get(&e.source.id)?;
            Some(playbook_ref(inst, version, state))
        }
        Body::Files(_) => {
            // The copy it was installed from; the same package in another source is listed apart.
            let r = h.installed.iter().find(|r| {
                r.state == "installed"
                    && r.kind == e.kind.as_str()
                    && r.package_id == e.id
                    && r.source["id"].as_str() == Some(e.source.id.as_str())
            })?;
            Some(MarketInstalledRef {
                installation: r.id.clone(),
                version: r.version.clone(),
                health: super::health(c, r, h).await,
            })
        }
        Body::Connector(card) => {
            let conn = workspace_account(card)?;
            let state = conn["state"].as_str().unwrap_or_default();
            let health = match state {
                "ready" if ready_account(conn) => kinds::working("Connected and working."),
                "new" | "signing_in" => kinds::needs(
                    "Signing in is not finished.",
                    "Finish connecting",
                    "connect",
                    Some(e.id.clone()),
                ),
                _ => kinds::broken("The connection needs repair.", "Repair", "connect", Some(e.id.clone())),
            };
            Some(MarketInstalledRef {
                installation: conn["id"].as_str()?.to_string(),
                version: String::new(),
                health,
            })
        }
        Body::Tool(t) => (t["installed"] == true).then(|| MarketInstalledRef {
            installation: t["name"].as_str().unwrap_or_default().to_string(),
            version: String::new(),
            health: kinds::working("On this computer, checked against its published checksum."),
        }),
        Body::Playbook { .. } => {
            let (inst, version, state) = h.playbooks.get(&e.id)?;
            Some(playbook_ref(inst, version, state))
        }
    }
}

fn playbook_ref(inst: &str, version: &str, state: &str) -> MarketInstalledRef {
    let health = match state {
        "active" => kinds::working("Running."),
        "changing" => {
            kinds::needs("A version change needs review.", "Open it", "open", Some(inst.to_string()))
        }
        "failed" => kinds::broken("Stopped part way.", "Open it", "open", Some(inst.to_string())),
        _ => kinds::needs(
            "Installed and paused until you switch it on.",
            "Open it",
            "open",
            Some(inst.to_string()),
        ),
    };
    MarketInstalledRef { installation: inst.to_string(), version: version.to_string(), health }
}

pub async fn listing(c: &Ctx, e: &Entry, all: &[Entry], h: &Here) -> MarketListing {
    let installed = installed(c, e, h).await;
    let update = match (&installed, e.package()) {
        (Some(i), _)
            if matches!(&e.body, Body::Playbook { .. }) && package::newer(&e.version, &i.version) =>
        {
            Some(e.version.clone())
        }
        (Some(i), Some(_)) => {
            let row = h.installed.iter().find(|r| r.id == i.installation);
            all.iter()
                .filter(|x| {
                    x.kind == e.kind
                        && x.id == e.id
                        && row.is_some_and(|r| r.source["id"] == x.source.id.as_str())
                })
                .filter(|x| package::newer(&x.version, &i.version))
                .map(|x| x.version.clone())
                .max_by(|a, b| {
                    if package::newer(a, b) { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less }
                })
        }
        _ => None,
    };
    MarketListing {
        kind: e.kind,
        id: e.id.clone(),
        version: e.version.clone(),
        title: e.title.clone(),
        summary: e.summary.clone(),
        category: e.category.clone(),
        publisher: e.publisher.clone(),
        identity: e.identity.clone(),
        source: e.source.clone(),
        licence: e.licence.clone(),
        installed,
        update,
        fits: fits(e, h),
        app_review: super::companions::review(c, e, all, h),
        companion_skills: e
            .package()
            .filter(|_| e.kind == PackageKind::Mcp)
            .into_iter()
            .flat_map(|p| &p.manifest.needs.packages)
            .filter_map(|dep| dep.strip_prefix("skill/").map(str::to_owned))
            .collect(),
    }
}

fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|d| {
        let f = d.join(program);
        f.is_file() || (cfg!(windows) && d.join(format!("{program}.exe")).is_file())
    })
}

/// The owner's own names, which a package may not take: the workspace's name and the agents'.
pub async fn owner_names(c: &Ctx) -> Vec<String> {
    let mut out = vec![];
    let me = c.workspace_opt();
    if let Ok(all) = c.call("workspaces.list", json!({})).await {
        for w in all.as_array().into_iter().flatten().filter(|w| w["id"].as_str() == me.as_deref()) {
            out.extend(w["name"].as_str().map(str::to_string));
        }
    }
    out
}

/// Everything wrong with a package that is not about this engine: findings in its text and who made it.
pub fn problems(e: &Entry, owner: &[String], pinned: Option<&str>) -> (Vec<Finding>, Vec<String>) {
    let Some(p) = e.package() else { return (vec![], vec![]) };
    let mut names =
        vec![("title", p.manifest.title.clone()), ("publisher name", p.manifest.publisher.name.clone())];
    if let Ok((a, _)) = super::content::agent(p) {
        names.push(("agent name", a.name));
    }
    let built_in = e.identity == Identity::BuiltIn;
    let findings = guard::findings(&p.files, &names, owner, built_in);
    let mut blocked: Vec<String> =
        findings.iter().filter(|f| f.blocks).map(|f| format!("{}: {}", f.file, f.text)).collect();
    if let Identity::Broken { why } = &e.identity {
        blocked.push(format!("Its signature does not hold: {why}"));
    }
    if !built_in && e.publisher.id == super::sources::BUILT_IN {
        blocked.push("It says it is from Chausar, but it did not come with Chausar.".into());
    }
    if let (Some(pin), Some(k)) = (pinned, e.identity.key())
        && pin != k
    {
        blocked.push(format!(
            "It is signed with a different key than {} used before. Someone else may be using their name.",
            e.publisher.name
        ));
    }
    if let Err(err) = super::content::check(p) {
        blocked.push(err.message);
    }
    if !package::compatible(&p.manifest) {
        blocked.push(format!(
            "It needs Chausar {}; this is {}.",
            p.manifest.engine,
            env!("CARGO_PKG_VERSION")
        ));
    }
    (findings, blocked)
}

/// Show the same editable settings for a file and a built-in playbook. An account is always a choice.
fn playbook_values(manifest: &Value) -> Vec<MarketValue> {
    manifest["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let text = |k: &str| p[k].as_str().map(str::to_string);
            Some(MarketValue {
                name: text("id")?,
                question: text("question")?,
                secret: false,
                default: p.get("default").filter(|v| !v.is_null() && p["kind"] != "connection").cloned(),
                kind: text("kind"),
                options: p["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| o.as_str().map(str::to_string))
                    .collect(),
                help: text("help"),
            })
        })
        .collect()
}

pub async fn detail(c: &Ctx, e: &Entry, all: &[Entry], h: &Here) -> Result<MarketDetail> {
    let ws = c.workspace()?.to_string();
    let listing = listing(c, e, all, h).await;
    let mut needs = vec![];
    let (mut powers, mut findings, mut blocked, mut values, mut changes, mut files) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let (description, cost): (String, String);
    let (mut homepage, mut content, mut about) = (None, None, Value::Null);
    let install_via;
    match &e.body {
        Body::Files(p) => {
            install_via = if p.manifest.kind == PackageKind::Playbook { "playbook" } else { "market" };
            let m = &p.manifest;
            // These are inert package files for the owner's review, never values
            // filled at installation or the current contents of a workspace skill.
            if matches!(m.kind, PackageKind::Agent | PackageKind::Skill | PackageKind::Mcp)
                && matches!(c.actor, chausar_kernel::Actor::Owner)
            {
                about = json!({"files":p.files});
            }
            if p.manifest.kind == PackageKind::Playbook {
                // A business someone shared: started through its own preview, from these files
                // as they arrived, after the same checks as any package from a stranger.
                let folder = super::content::playbook_files(p);
                if let Some(text) = p.files.get("playbook.yaml")
                    && let Ok(manifest) = serde_norway::from_str::<Value>(text)
                {
                    values = playbook_values(&manifest);
                }
                about = json!({ "files": folder });
            }
            let owner = owner_names(c).await;
            let pinned = c.read(|db| store::pinned_key(db, &ws, &m.publisher.id))?;
            (findings, blocked) = problems(e, &owner, pinned.as_deref());
            let (pw, more) = powers::powers(&c.k, p);
            powers = pw;
            blocked.extend(more.iter().filter(|f| f.blocks).map(|f| f.text.clone()));
            findings.extend(more);
            if m.kind == PackageKind::Dashboard
                && let Ok(doc) = super::content::dashboard(p)
            {
                let tables = super::tables::needs(c, &doc).await;
                if let Some(missing) = tables.iter().find(|need| !need.ready) {
                    blocked.push(missing.words.clone());
                }
                needs.extend(tables);
            }
            for id in &m.needs.connectors {
                let title = h.connectors.get(id).cloned().unwrap_or_else(|| id.clone());
                if !h.connectors.contains_key(id) {
                    blocked.push(format!("It needs {id}, which this Chausar cannot connect to."));
                }
                needs.push(MarketNeed {
                    kind: "connector".into(),
                    id: id.clone(),
                    ready: h.connected.contains_key(id),
                    words: if h.connected.contains_key(id) {
                        format!("Uses your {title} account.")
                    } else {
                        format!("Connect {title}. You are asked once it is installed.")
                    },
                    title,
                });
            }
            for prog in &m.needs.programs {
                let ready = on_path(prog);
                needs.push(MarketNeed {
                    kind: "program".into(),
                    id: prog.clone(),
                    title: prog.clone(),
                    ready,
                    words: if ready {
                        format!("{prog} is on this computer.")
                    } else {
                        format!("{prog} is not on this computer. Install it before starting this.")
                    },
                });
            }
            if m.needs.ai {
                let ready = h.ai.unwrap_or(true);
                needs.push(MarketNeed {
                    kind: "ai".into(),
                    id: "ai".into(),
                    title: "An AI".into(),
                    ready,
                    words: if ready {
                        "Uses the AI you connected.".into()
                    } else {
                        "Connect an AI first, in Settings.".into()
                    },
                });
            }
            for dep in &m.needs.packages {
                let (k, id) = dep.split_once('/').unwrap_or_default();
                let app = m.kind == PackageKind::Mcp;
                let found = all
                    .iter()
                    .find(|x| x.kind.as_str() == k && x.id == id && (!app || x.source.id == e.source.id));
                let mut review_first = false;
                let have = if app {
                    use super::companions::MarketAppSkillStatus::*;
                    let status = listing
                        .app_review
                        .as_ref()
                        .and_then(|r| r.skills.iter().find(|s| s.id == id))
                        .map(|s| s.status);
                    if matches!(status, Some(Update | Conflict))
                        || (listing.installed.is_some() && status == Some(New))
                    {
                        review_first = true;
                        if !blocked.iter().any(|w| w == super::companions::REVIEW) {
                            blocked.push(super::companions::REVIEW.into());
                        }
                    }
                    status == Some(Saved)
                } else {
                    h.installed.iter().any(|r| r.kind == k && r.package_id == id)
                };
                if found.is_none() && !have {
                    blocked.push(format!("It needs {dep}, which no source of yours has."));
                }
                needs.push(MarketNeed {
                    kind: "package".into(),
                    id: dep.clone(),
                    title: found.map_or(dep.clone(), |x| x.title.clone()),
                    ready: have,
                    words: if review_first {
                        super::companions::REVIEW.into()
                    } else if have {
                        "Already installed.".into()
                    } else {
                        "Installed first, from the same place.".into()
                    },
                });
            }
            if m.kind == PackageKind::Mcp
                && let Ok(s) = super::content::server(p)
            {
                if let Some(inst) = &listing.installed
                    && listing.update.is_some()
                    && let Some(row) = h.installed.iter().find(|row| row.id == inst.installation)
                    && let Ok(old) = package::parse(row.files.clone())
                    && !super::content::same_setup(&old, p).unwrap_or(false)
                {
                    blocked.push(super::content::SETUP_CHANGED.into());
                }
                values = s
                    .values
                    .iter()
                    .map(|v| MarketValue {
                        name: v.name.clone(),
                        question: v.question.clone(),
                        secret: v.secret || v.put.as_deref() != Some("arg"),
                        default: None,
                        kind: Some(v.put.clone().unwrap_or_else(|| "env".into())),
                        options: vec![],
                        help: None,
                    })
                    .collect();
            }
            description = m.description.clone();
            homepage = m.homepage.clone();
            cost = m.cost.clone().unwrap_or_else(|| "Free.".into());
            changes = m.changes.clone();
            files = p
                .files
                .iter()
                .map(|(k, v)| MarketFile { path: k.clone(), sha256: package::sha256(v), bytes: v.len() })
                .collect();
            content = Some(p.hash.clone());
        }
        Body::Connector(card) => {
            install_via = "connect";
            description = card["enables"].as_str().unwrap_or_default().into();
            homepage = card["docs_url"].as_str().map(str::to_string);
            cost = card["cost"].as_str().unwrap_or_default().into();
            let mut by: BTreeMap<Effect, Vec<String>> = BTreeMap::new();
            for v in card["verbs"].as_array().into_iter().flatten() {
                if let Ok(eff) = serde_json::from_value::<Effect>(v["effect"].clone()) {
                    by.entry(eff).or_default().push(format!(
                        "{} ({})",
                        v["title"].as_str().unwrap_or(""),
                        v["tool"].as_str().unwrap_or("")
                    ));
                }
            }
            powers = by
                .into_iter()
                .rev()
                .map(|(effect, tools)| Power {
                    effect,
                    words: powers::words(effect).into(),
                    tools,
                    caution: Some("Agents ask you first unless you allow it.".into()),
                })
                .collect();
            about = card.clone();
        }
        Body::Tool(t) => {
            install_via = "content";
            description = t["enables"].as_str().unwrap_or_default().into();
            homepage = t["licence_url"].as_str().map(str::to_string);
            let mb = t["size_bytes"]
                .as_u64()
                .map(|b| format!(" It is about {} MB.", b.div_ceil(1_000_000)))
                .unwrap_or_default();
            cost = format!("Free to download from {}.{mb}", powers::host(t["url"].as_str().unwrap_or("")));
            if t["installable"] != true {
                blocked.push("Its publisher lists no checksum, so Chausar will not fetch it.".into());
            }
            powers = vec![Power {
                effect: Effect::Fetch,
                words: "Download one file, checked against its published checksum".into(),
                tools: vec![],
                caution: None,
            }];
            about = t.clone();
        }
        Body::Playbook { path, manifest } => {
            install_via = "playbook";
            description = manifest["summary"].as_str().unwrap_or_default().into();
            cost = "What it costs to run is in its preview.".into();
            about = json!({"path": path});
            values = playbook_values(manifest);
        }
    }
    let update_changes = update_of(c, e, all, &listing, h, &mut blocked);
    // Every part installed with it is shown like the package itself, and the yes covers its files.
    let mut parts = vec![];
    let mut total = powers.clone();
    if let Body::Files(p) = &e.body
        && !p.manifest.needs.packages.is_empty()
        && e.kind != PackageKind::Playbook
    {
        match super::life::order(all, e, &h.installed) {
            Ok(plan) => {
                let owner = owner_names(c).await;
                for x in plan.iter().filter(|x| !(x.kind == e.kind && x.id == e.id)) {
                    let Some(xp) = x.package() else { continue };
                    if matches!(c.actor, chausar_kernel::Actor::Owner)
                        && matches!(x.kind, PackageKind::Agent | PackageKind::Skill | PackageKind::Mcp)
                    {
                        let key = format!("{}/{}", x.kind.as_str(), x.id);
                        about["parts"][&key] =
                            json!({"files": xp.files, "source": x.source.id, "content": xp.hash});
                    }
                    if x.kind == PackageKind::Mcp
                        && super::content::server(xp).is_ok_and(|s| !s.values.is_empty())
                    {
                        blocked
                            .push(format!("Set up {} separately before installing this package.", x.title));
                    }
                    let pinned = c.read(|db| store::pinned_key(db, &ws, &x.publisher.id))?;
                    let (mut found, stops) = problems(x, &owner, pinned.as_deref());
                    let (pw, more) = powers::powers(&c.k, xp);
                    blocked.extend(stops.into_iter().map(|b| format!("{}: {b}", x.title)));
                    blocked
                        .extend(more.iter().filter(|f| f.blocks).map(|f| format!("{}: {}", x.title, f.text)));
                    found.extend(more);
                    total.extend(pw.iter().cloned());
                    parts.push(MarketPart {
                        kind: x.kind,
                        id: x.id.clone(),
                        title: x.title.clone(),
                        version: x.version.clone(),
                        summary: x.summary.clone(),
                        publisher: x.publisher.name.clone(),
                        identity: x.identity.clone(),
                        source: x.source.title.clone(),
                        powers: pw,
                        findings: found,
                        files: xp
                            .files
                            .iter()
                            .map(|(k, v)| MarketFile {
                                path: k.clone(),
                                sha256: package::sha256(v),
                                bytes: v.len(),
                            })
                            .collect(),
                    });
                }
                content = Some(super::life::plan_hash(&plan));
            }
            Err(err) => blocked.push(err.message),
        }
    }
    let total = merge(total);
    let skill_md = match (e.kind, &e.identity, &e.body) {
        (PackageKind::Skill, Identity::BuiltIn, Body::Files(p)) => p.files.get("SKILL.md").cloned(),
        _ => None,
    };
    Ok(MarketDetail {
        listing,
        skill_md,
        description,
        homepage,
        parts,
        total,
        powers,
        needs,
        cost,
        changes,
        files,
        content,
        findings,
        blocked,
        stays: if e.kind == PackageKind::Agent
            && e.package().is_some_and(|p| p.files.contains_key(super::agent_template::FILE))
        {
            super::agent_template::STAYS.into()
        } else {
            kinds::stays(e.kind).into()
        },
        install_via: install_via.into(),
        values,
        update_changes,
        about,
    })
}

fn update_of(
    c: &Ctx,
    e: &Entry,
    all: &[Entry],
    l: &MarketListing,
    h: &Here,
    blocked: &mut Vec<String>,
) -> Option<MarketUpdate> {
    let to = l.update.as_ref()?;
    let row = h.installed.iter().find(|r| Some(&r.id) == l.installed.as_ref().map(|i| &i.installation))?;
    let new = all.iter().find(|x| {
        x.kind == e.kind && x.id == e.id && &x.version == to && row.source["id"] == x.source.id.as_str()
    })?;
    let np = new.package()?;
    let old = package::parse(row.files.clone()).ok()?;
    // Check the actual update from the installed source. Keep the release notes
    // visible without offering a write that the revision check will refuse.
    if new.kind == PackageKind::Skill && !super::companions::intact(c, row, new).unwrap_or(false) {
        blocked.push(super::companions::CHANGED.into());
    }
    let (before, _) = powers::powers(&c.k, &old);
    let (after, _) = powers::powers(&c.k, np);
    let had: BTreeSet<(Effect, String)> =
        before.iter().flat_map(|p| p.tools.iter().map(move |t| (p.effect, t.clone()))).collect();
    let new_powers = after
        .into_iter()
        .filter_map(|mut p| {
            p.tools.retain(|t| !had.contains(&(p.effect, t.clone())));
            let wholly_new = !before.iter().any(|b| b.words == p.words);
            (!p.tools.is_empty() || wholly_new).then_some(p)
        })
        .collect();
    Some(MarketUpdate {
        from: row.version.clone(),
        to: to.clone(),
        changes: np
            .manifest
            .changes
            .iter()
            .filter(|ch| package::newer(&ch.version, &row.version))
            .cloned()
            .collect(),
        new_powers,
        content: super::companions::update_hash(new, all).ok()?,
        publisher_changed: row.publisher["id"] != np.manifest.publisher.id.as_str()
            || row.publisher["key"].as_str() != new.identity.key(),
    })
}

/// The powers of several packages as one list: each kind of power once, with every tool behind it.
fn merge(all: Vec<Power>) -> Vec<Power> {
    let mut by: BTreeMap<(Effect, String), (BTreeSet<String>, Option<String>)> = BTreeMap::new();
    for p in all {
        let e = by.entry((p.effect, p.words)).or_default();
        e.0.extend(p.tools);
        if e.1.is_none() {
            e.1 = p.caution;
        }
    }
    let mut out: Vec<Power> = by
        .into_iter()
        .map(|((effect, words), (tools, caution))| Power {
            effect,
            words,
            tools: tools.into_iter().collect(),
            caution,
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.effect));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_free_verified_account_wins_even_when_a_newer_login_is_incomplete() {
        let mut card = json!({"connections":[
            {"id":"removed","orphaned":false,"state":"removed","account":"old"},
            {"id":"client","orphaned":false,"state":"ready","account":"one","belongs_to":{"id":"customer"}},
            {"id":"orphan","orphaned":true,"state":"ready","account":"two"}
        ]});
        assert!(workspace_account(&card).is_none());
        card["connections"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"empty","state":"ready","orphaned":false,"account":null}));
        assert!(!ready_account(workspace_account(&card).unwrap()));
        card["connections"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"ours","state":"ready","orphaned":false,"account":"three"}));
        assert_eq!(workspace_account(&card).unwrap()["id"], "ours");
    }
}
