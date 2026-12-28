//! Where packages come from: the catalogue inside Chausar, folders and addresses the owner added,
//! files they imported, and what Chausar already knows how to add (its connectors, content tools
//! and the playbooks folder). Reading never runs anything; an address is read only when the owner
//! added it and asked.

use super::package::{self, Package, PackageKind, Publisher};
use super::sign::{self, Identity};
use super::{shipped, store};
use chausar_kernel::{Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const BUILT_IN: &str = "chausar";
pub const IMPORTED: &str = "imported";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketSourceRef")]
pub struct SourceRef {
    pub id: String,
    pub title: String,
    /// chausar | folder | address | imported
    pub kind: String,
    #[serde(default)]
    pub organisation: bool,
}
impl SourceRef {
    pub fn built_in() -> Self {
        SourceRef {
            id: BUILT_IN.into(),
            title: "Comes with Chausar".into(),
            kind: BUILT_IN.into(),
            organisation: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Body {
    Files(Box<Package>),
    /// A connector card from `connectors.list`.
    Connector(Value),
    /// A content tool from `content.tools`.
    Tool(Value),
    /// A playbook folder on this computer, with its `playbook.yaml` read loosely.
    Playbook {
        path: String,
        manifest: Value,
    },
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub kind: PackageKind,
    pub id: String,
    pub version: String,
    pub title: String,
    pub summary: String,
    pub category: String,
    pub publisher: Publisher,
    pub identity: Identity,
    pub source: SourceRef,
    pub licence: String,
    pub body: Body,
}
impl Entry {
    pub fn from_package(p: Package, source: SourceRef) -> Self {
        let identity = if source.kind == BUILT_IN { Identity::BuiltIn } else { sign::identify(&p) };
        let m = &p.manifest;
        Entry {
            kind: m.kind,
            id: m.id.clone(),
            version: m.version.clone(),
            title: m.title.clone(),
            summary: m.summary.clone(),
            category: m.category.clone(),
            publisher: m.publisher.clone(),
            licence: m.licence.clone(),
            identity,
            source,
            body: Body::Files(Box::new(p)),
        }
    }
    pub fn package(&self) -> Option<&Package> {
        match &self.body {
            Body::Files(p) => Some(p),
            _ => None,
        }
    }
    pub fn hash(&self) -> Option<String> {
        self.package().map(|p| p.hash.clone())
    }
}

/// Packages in a folder: every folder holding a `package.yaml`, and every `*.chausar.json` file,
/// two levels deep at most. One that cannot be read is reported and left out.
pub fn read_folder(root: &Path) -> (Vec<Package>, Vec<String>) {
    let (mut out, mut problems) = (vec![], vec![]);
    let mut dirs = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        if dir.join(package::MANIFEST).is_file() {
            match read_package_dir(&dir).and_then(|f| package::parse(f).map_err(|e| e.message)) {
                Ok(p) => out.push(p),
                Err(e) => problems.push(format!("{}: {e}", dir.display())),
            }
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            problems.push(format!("{} cannot be opened.", dir.display()));
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || std::fs::symlink_metadata(&p).map(|m| m.is_symlink()).unwrap_or(true)
            {
                continue;
            }
            if p.is_dir() && depth < 2 {
                dirs.push((p, depth + 1));
            } else if name.ends_with(".chausar.json") {
                match std::fs::read_to_string(&p)
                    .map_err(|e| e.to_string())
                    .and_then(|t| package::from_file(&t).map_err(|e| e.message))
                {
                    Ok(pk) => out.push(pk),
                    Err(e) => problems.push(format!("{name}: {e}")),
                }
            }
        }
    }
    out.sort_by(|a, b| (a.manifest.kind, &a.manifest.id).cmp(&(b.manifest.kind, &b.manifest.id)));
    (out, problems)
}

fn read_package_dir(dir: &Path) -> std::result::Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let meta = std::fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
            if name.starts_with('.') || meta.is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
                continue;
            }
            total += meta.len() as usize;
            if meta.len() as usize > package::MAX_FILE || total > package::MAX_TOTAL {
                return Err("the package is too large".into());
            }
            let rel = p.strip_prefix(dir).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            let text = String::from_utf8(
                crate::load::plain(&p, package::MAX_FILE).map_err(|why| format!("{rel} {why}"))?,
            )
            .map_err(|_| format!("{rel} is not text"))?;
            out.insert(rel, text);
        }
    }
    Ok(out)
}

/// The folder of playbooks that comes with Chausar: `CHAUSAR_PLAYBOOKS`, next to the program,
/// or in a build from source the repository's own.
pub fn playbooks_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CHAUSAR_PLAYBOOKS") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    for c in
        [dir.join("playbooks"), dir.join("../Resources/playbooks"), dir.join("../share/chausar/playbooks")]
    {
        if c.is_dir() {
            return Some(c);
        }
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks");
    (cfg!(debug_assertions) && repo.is_dir()).then_some(repo)
}

fn playbooks() -> Vec<Entry> {
    let Some(dir) = playbooks_dir() else { return vec![] };
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let mut out = vec![];
    for e in rd.flatten() {
        let p = e.path();
        let Ok(text) = std::fs::read_to_string(p.join("playbook.yaml")) else { continue };
        let Ok(m) = serde_norway::from_str::<Value>(&text) else { continue };
        let s = |k: &str| m[k].as_str().unwrap_or_default().to_string();
        if s("id").is_empty() {
            continue;
        }
        out.push(Entry {
            kind: PackageKind::Playbook,
            id: s("id"),
            version: s("version"),
            title: s("title"),
            summary: s("summary"),
            category: "business".into(),
            publisher: Publisher { id: BUILT_IN.into(), name: "Chausar".into() },
            identity: Identity::BuiltIn,
            source: SourceRef::built_in(),
            // Its own licence, as it states it.
            licence: Some(s("licence")).filter(|l| !l.is_empty()).unwrap_or_else(|| "Apache-2.0".into()),
            body: Body::Playbook { path: p.to_string_lossy().to_string(), manifest: m.clone() },
        });
    }
    out
}

async fn connectors(c: &Ctx) -> Vec<Entry> {
    let Ok(v) = c.call("connectors.list", json!({})).await else { return vec![] };
    v["connectors"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|card| {
            let s = |k: &str| card[k].as_str().unwrap_or_default().to_string();
            Entry {
                kind: PackageKind::Connection,
                id: s("id"),
                version: String::new(),
                title: s("name"),
                summary: s("enables"),
                category: s("category"),
                publisher: Publisher { id: BUILT_IN.into(), name: "Chausar".into() },
                identity: Identity::BuiltIn,
                source: SourceRef::built_in(),
                licence: String::new(),
                body: Body::Connector(card.clone()),
            }
        })
        .collect()
}

async fn tools(c: &Ctx) -> Vec<Entry> {
    let Ok(v) = c.call("content.tools", json!({})).await else { return vec![] };
    v.as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let s = |k: &str| t[k].as_str().unwrap_or_default().to_string();
            Entry {
                kind: PackageKind::Creative,
                id: s("name").replace(':', "-"),
                version: String::new(),
                title: s("title"),
                summary: s("enables"),
                category: "content".into(),
                publisher: Publisher { id: BUILT_IN.into(), name: "Chausar".into() },
                identity: Identity::BuiltIn,
                source: SourceRef::built_in(),
                licence: s("licence"),
                body: Body::Tool(t.clone()),
            }
        })
        .collect()
}

pub(super) fn built_in() -> Vec<Entry> {
    shipped::packages().into_iter().map(|p| Entry::from_package(p, SourceRef::built_in())).collect()
}

/// Every package from every source, newest version per source.
pub async fn all(c: &Ctx) -> Result<(Vec<Entry>, Vec<String>)> {
    let ws = c.workspace()?.to_string();
    let mut out = built_in();
    let mut problems = vec![];
    let (sources, kept) = c.read(|db| Ok((store::sources(db, &ws)?, store::kept(db, &ws)?)))?;
    for s in &sources {
        let r = SourceRef {
            id: s.id.clone(),
            title: s.title.clone(),
            kind: s.kind.clone(),
            organisation: s.organisation,
        };
        if s.kind == "folder" {
            let (ps, bad) = read_folder(Path::new(&s.location));
            problems.extend(bad.into_iter().map(|b| format!("{}: {b}", s.title)));
            out.extend(ps.into_iter().map(|p| Entry::from_package(p, r.clone())));
        }
    }
    for (sid, files) in kept {
        let r = if sid == IMPORTED {
            SourceRef {
                id: IMPORTED.into(),
                title: "Imported from a file".into(),
                kind: IMPORTED.into(),
                organisation: false,
            }
        } else if let Some(s) = sources.iter().find(|s| s.id == sid) {
            SourceRef {
                id: s.id.clone(),
                title: s.title.clone(),
                kind: s.kind.clone(),
                organisation: s.organisation,
            }
        } else {
            continue;
        };
        if let Ok(p) = package::parse(files) {
            out.push(Entry::from_package(p, r));
        }
    }
    out.extend(c.read(super::community::published)?);
    out.extend(connectors(c).await);
    out.extend(tools(c).await);
    out.extend(playbooks());
    // Newest version of each package per source.
    out.sort_by(|a, b| {
        (a.kind, &a.id, &a.source.id).cmp(&(b.kind, &b.id, &b.source.id)).then_with(|| {
            if package::newer(&b.version, &a.version) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Less
            }
        })
    });
    out.dedup_by(|b, a| a.kind == b.kind && a.id == b.id && a.source.id == b.source.id);
    Ok((out, problems))
}

/// One package: from the source named, or the one installed from, or Chausar's own first.
pub fn pick<'a>(all: &'a [Entry], kind: PackageKind, id: &str, source: Option<&str>) -> Result<&'a Entry> {
    let mut hits: Vec<&Entry> = all.iter().filter(|e| e.kind == kind && e.id == id).collect();
    if let Some(s) = source {
        hits.retain(|e| e.source.id == s);
    }
    hits.sort_by_key(|e| e.source.id != BUILT_IN);
    hits.first().copied().ok_or_else(|| {
        Error::not_found("package", &format!("{}/{id}", kind.as_str()))
            .recovery("Look for it in the marketplace again; its source may have changed.")
    })
}

/// Read an owner's address: `{location}/index.json` with `{format, packages: [package files]}`.
pub async fn fetch_address(location: &str) -> Result<Vec<Package>> {
    let base = location.trim_end_matches('/');
    let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|p| base.starts_with(p));
    if !base.starts_with("https://") && !local {
        return Err(Error::invalid("Use an https address.")
            .recovery("Packages read without encryption could be changed on the way."));
    }
    let url = if base.ends_with(".json") { base.to_string() } else { format!("{base}/index.json") };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(Error::internal)?;
    let res = client.get(&url).send().await.map_err(|e| {
        Error::new(chausar_kernel::Code::Unavailable, "That address did not answer.")
            .recovery("Check the address and that you are online.")
            .detail(e)
    })?;
    if !res.status().is_success() {
        return Err(Error::new(
            chausar_kernel::Code::Unavailable,
            format!("That address answered {}.", res.status().as_u16()),
        ));
    }
    let bytes = res.bytes().await.map_err(Error::internal)?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(Error::invalid("The list at that address is larger than 8 MB."));
    }
    let v: Value = serde_json::from_slice(&bytes)
        .map_err(|_| Error::invalid("That address does not hold a list of Chausar packages."))?;
    if v["format"] != "chausar.catalog/1" {
        return Err(Error::invalid("That address does not hold a list of Chausar packages."));
    }
    let mut out = vec![];
    for f in v["packages"].as_array().into_iter().flatten() {
        let files: BTreeMap<String, String> = serde_json::from_value(f["files"].clone()).unwrap_or_default();
        out.push(package::parse(files)?);
    }
    Ok(out)
}
