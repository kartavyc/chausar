//! One package, of any kind: a `package.yaml` manifest and the files it brings, all text. The same
//! shape comes from the catalogue that ships with Chausar, a folder, an organisation's address or a
//! shared file. Its identity is the hash of every file in it, so what was shown is what is installed.

use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const FORMAT: &str = "chausar.package/1";
/// A package as one file, for sharing and importing.
pub const FILE_FORMAT: &str = "chausar.package-file/1";
pub const MANIFEST: &str = "package.yaml";
pub const SIGNATURE: &str = "package.sig";
/// Largest file and whole package. Packages are text and small; anything bigger is a mistake.
pub const MAX_FILE: usize = 256 * 1024;
pub const MAX_TOTAL: usize = 2 * 1024 * 1024;

/// Everything that can be added to Chausar from the marketplace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "MarketPackageKind")]
pub enum PackageKind {
    Playbook,
    Agent,
    Skill,
    Mcp,
    Connection,
    Workflow,
    Dashboard,
    Creative,
}
impl PackageKind {
    pub const ALL: [PackageKind; 8] = [
        Self::Playbook,
        Self::Agent,
        Self::Skill,
        Self::Mcp,
        Self::Connection,
        Self::Workflow,
        Self::Dashboard,
        Self::Creative,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playbook => "playbook",
            Self::Agent => "agent",
            Self::Skill => "skill",
            Self::Mcp => "mcp",
            Self::Connection => "connection",
            Self::Workflow => "workflow",
            Self::Dashboard => "dashboard",
            Self::Creative => "creative",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
    /// Kinds whose packages are files the market installs itself. The others are Chausar's own
    /// connectors, content tools and playbooks, installed through their owners' own steps.
    pub fn from_files(self) -> bool {
        matches!(self, Self::Agent | Self::Skill | Self::Mcp | Self::Workflow | Self::Dashboard)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketPublisher")]
pub struct Publisher {
    /// Short and lower-case, such as `chausar` or `ledgerline`.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[schemars(rename = "MarketNeeds")]
pub struct Needs {
    /// Connector ids, such as `gmail`.
    pub connectors: Vec<String>,
    /// Programs that must be on this computer, such as `npx` or `uvx`.
    pub programs: Vec<String>,
    /// Whether it needs an AI to do its work.
    pub ai: bool,
    /// Other packages, as `kind/id`, installed first.
    pub packages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketChange")]
pub struct Change {
    pub version: String,
    pub text: String,
}

/// When a package fits this business. The reason shown is worked out from what the workspace
/// really has, never written by the package.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "FitText", into = "FitText")]
#[schemars(rename = "MarketFit")]
pub enum Fit {
    /// A connector the owner has connected.
    Connector(String),
    /// A record type with at least one record.
    Records(String),
    /// An installed playbook.
    Playbook(String),
}

/// How a fit is written: `connector: gmail`, `records: invoice` or `playbook: tidy-books`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketFitText")]
pub struct FitText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<String>,
}

impl TryFrom<FitText> for Fit {
    type Error = String;
    fn try_from(t: FitText) -> std::result::Result<Self, String> {
        match (t.connector, t.records, t.playbook) {
            (Some(c), None, None) => Ok(Fit::Connector(c)),
            (None, Some(r), None) => Ok(Fit::Records(r)),
            (None, None, Some(p)) => Ok(Fit::Playbook(p)),
            _ => Err("a fit names one connector, records or playbook".into()),
        }
    }
}

impl From<Fit> for FitText {
    fn from(f: Fit) -> Self {
        match f {
            Fit::Connector(c) => FitText { connector: Some(c), ..Default::default() },
            Fit::Records(r) => FitText { records: Some(r), ..Default::default() },
            Fit::Playbook(p) => FitText { playbook: Some(p), ..Default::default() },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketManifest")]
pub struct Manifest {
    pub format: String,
    pub kind: PackageKind,
    pub id: String,
    pub version: String,
    pub title: String,
    /// One line: what it is for.
    pub summary: String,
    #[serde(default)]
    pub description: String,
    pub category: String,
    pub publisher: Publisher,
    /// SPDX identifier of the package's own licence.
    pub licence: String,
    /// Where its makers document it.
    #[serde(default)]
    pub homepage: Option<String>,
    /// Engine versions it works with, such as `>=0.1.0`.
    #[serde(default = "any_engine")]
    pub engine: String,
    #[serde(default)]
    pub needs: Needs,
    /// What it costs, in words, when anything does.
    #[serde(default)]
    pub cost: Option<String>,
    /// The tools it says it uses (`money.*`, `inbox.send`). What it really uses is worked out from
    /// its files; anything more than this is refused as a hidden power.
    #[serde(default)]
    pub may: Vec<String>,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub fits: Vec<Fit>,
    #[serde(default)]
    pub tags: Vec<String>,
}
fn any_engine() -> String {
    ">=0.1.0".into()
}

/// A package with its files and identity.
#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: Manifest,
    /// Every file by relative path, the manifest and signature included.
    pub files: BTreeMap<String, String>,
    pub hash: String,
}

/// The package file as shared.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketPackageFile")]
pub struct PackageFile {
    pub format: String,
    pub files: BTreeMap<String, String>,
}

pub fn sha256(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The package's identity: a hash over each file's path and hash, the signature left out.
pub fn hash_files(files: &BTreeMap<String, String>) -> String {
    let mut h = Sha256::new();
    for (path, text) in files.iter().filter(|(p, _)| p.as_str() != SIGNATURE) {
        h.update(sha256(text).as_bytes());
        h.update(b"  ");
        h.update(path.as_bytes());
        h.update(b"\n");
    }
    hex::encode(h.finalize())
}

fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && !p.starts_with('/')
        && p.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && !c.starts_with('.'))
        && !p.contains('\\')
}

fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
}

/// Read and check a package's files. Nothing in them is run.
pub fn parse(files: BTreeMap<String, String>) -> Result<Package> {
    let bad = |m: String| Error::invalid(m).recovery("Ask whoever made the package for a corrected copy.");
    let mut total = 0;
    for (p, t) in &files {
        if !safe_path(p) {
            return Err(bad(format!("The package has a file with an unusable name: \"{p}\".")));
        }
        if t.len() > MAX_FILE {
            return Err(bad(format!("{p} is larger than {} KB.", MAX_FILE / 1024)));
        }
        total += t.len();
    }
    if total > MAX_TOTAL || files.len() > 64 {
        return Err(bad("The package is too large.".into()));
    }
    let text = files.get(MANIFEST).ok_or_else(|| bad("The package has no package.yaml.".into()))?;
    let de = serde_norway::Deserializer::from_str(text);
    let manifest: Manifest = serde_path_to_error::deserialize(de)
        .map_err(|e| bad(format!("package.yaml, {}: {}", e.path(), e.inner())))?;
    if manifest.format != FORMAT {
        return Err(bad(format!(
            "package.yaml says format \"{}\"; this Chausar reads {FORMAT}.",
            manifest.format
        )));
    }
    if !safe_id(&manifest.id) || !safe_id(&manifest.publisher.id) {
        return Err(bad("A package id and a publisher id are lower-case letters, digits and dashes.".into()));
    }
    if semver::Version::parse(&manifest.version).is_err() {
        return Err(bad(format!("\"{}\" is not a version like 1.2.0.", manifest.version)));
    }
    if semver::VersionReq::parse(&manifest.engine).is_err() {
        return Err(bad(format!("\"{}\" is not a range of engine versions.", manifest.engine)));
    }
    let short = |s: &str, n: usize| !s.trim().is_empty() && s.chars().count() <= n;
    if !short(&manifest.title, 80) || !short(&manifest.summary, 200) || !short(&manifest.publisher.name, 80) {
        return Err(bad("A package needs a title, a one-line summary and a publisher name.".into()));
    }
    if manifest.description.chars().count() > 4000 {
        return Err(bad("The description is longer than 4,000 characters.".into()));
    }
    for dep in &manifest.needs.packages {
        let ok = dep.split_once('/').is_some_and(|(k, id)| PackageKind::parse(k).is_some() && safe_id(id));
        if !ok {
            return Err(bad(format!("\"{dep}\" is not a package like skill/polite-reminder.")));
        }
    }
    // A business playbook travels as a file too: one its owner shared after customising it.
    if !manifest.kind.from_files() && manifest.kind != PackageKind::Playbook {
        return Err(bad(format!(
            "A {} comes with Chausar and cannot be a package file.",
            manifest.kind.as_str()
        )));
    }
    let hash = hash_files(&files);
    Ok(Package { manifest, files, hash })
}

/// A package from one shared file.
pub fn from_file(text: &str) -> Result<Package> {
    let f: PackageFile = serde_json::from_str(text).map_err(|_| {
        Error::invalid("That file is not a Chausar package.")
            .recovery("Use a file shared from a Chausar marketplace.")
    })?;
    if f.format != FILE_FORMAT {
        return Err(Error::invalid("That file is not a Chausar package this version can read."));
    }
    parse(f.files)
}

pub fn to_file(files: &BTreeMap<String, String>) -> String {
    serde_json::to_string_pretty(&PackageFile { format: FILE_FORMAT.into(), files: files.clone() })
        .unwrap_or_default()
}

/// Whether this engine is one the package says it works with.
pub fn compatible(m: &Manifest) -> bool {
    let engine = semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("engine version");
    semver::VersionReq::parse(&m.engine).is_ok_and(|r| r.matches(&engine))
}

/// `a` is newer than `b`.
pub fn newer(a: &str, b: &str) -> bool {
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}
