//! Treat the registry as an untrusted index. Never forward its environment, free text,
//! package-manager commands, links or arguments to the launcher.
use super::bad;
use crate::{acp::catalog::Program, fault};
use chausar_kernel::Result;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub(super) const LIMIT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(in crate::manage) struct AcpEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub target: String,
    pub packages: Vec<String>,
    pub download: Option<AcpBinary>,
    pub provider_id: Option<String>,
    pub installed: bool,
    pub revision: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub(in crate::manage) struct AcpBinary {
    pub archive: String,
    pub sha256: String,
    pub command: String,
    pub args: Vec<String>,
}

fn word(s: &str, max: usize) -> bool {
    s.len() <= max
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
        && fault::scrub(s) == s
}

pub(super) fn relative(s: &str) -> Option<&str> {
    let path = s.strip_prefix("./").unwrap_or(s);
    (path.len() <= 256 && path.split('/').all(|part| word(part, 128))).then_some(path)
}

fn launch_args(v: &Value) -> Option<Vec<String>> {
    if v.get("env").is_some_and(|env| !env.as_object().is_some_and(|m| m.is_empty())) {
        return None;
    }
    let args: Vec<String> = match v.get("args") {
        None => vec![],
        Some(a) => serde_json::from_value(a.clone()).ok()?,
    };
    match args.as_slice() {
        [] => Some(args),
        [a] if matches!(a.as_str(), "acp" | "--acp" | "--experimental-acp" | "--stdio" | "stdio") => {
            Some(args)
        }
        _ => None,
    }
}

// Only direct, credential-free GitHub release assets. The sole permitted CDN redirect
// is checked separately. In particular, no registry-supplied path becomes a local path.
fn binary(v: &Value) -> Option<AcpBinary> {
    let archive = v["archive"].as_str()?;
    let path = archive.strip_prefix("https://github.com/")?;
    let parts: Vec<_> = relative(path)?.split('/').collect();
    if !matches!(parts.as_slice(), [_, _, "releases", "download", _, _])
        || path.starts_with("./")
        || archive.ends_with(".zip")
    {
        return None;
    }
    let sha256 = v["sha256"].as_str()?;
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(AcpBinary {
        archive: archive.into(),
        sha256: sha256.to_ascii_lowercase(),
        command: relative(v["cmd"].as_str()?)?.into(),
        args: launch_args(v)?,
    })
}

fn package(v: &Value, npm: bool) -> Option<&str> {
    let spec = v["package"].as_str()?;
    let (name, version) =
        spec.rsplit_once('@').or_else(|| (!npm).then(|| spec.rsplit_once("==")).flatten())?;
    let scoped = npm
        && name
            .strip_prefix('@')
            .and_then(|s| s.split_once('/'))
            .is_some_and(|(scope, name)| word(scope, 80) && word(name, 80));
    if !scoped && !word(name, 128) || !word(version, 64) || spec.len() > 256 {
        return None;
    }
    let core = version.trim_start_matches('v').split(['-', '+']).next()?;
    let mut numbers = core.split('.');
    ((0..3).all(|_| {
        numbers.next().is_some_and(|num| !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()))
    }) && numbers.next().is_none())
    .then_some(spec)
}

pub(super) fn target() -> String {
    let os = if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS };
    format!("{os}-{}", std::env::consts::ARCH)
}

fn entry(v: &Value, target: &str, known: &[Program]) -> Option<AcpEntry> {
    let id = v["id"].as_str()?;
    let name = v["name"].as_str()?;
    let version = v["version"].as_str()?;
    let dist = v["distribution"].as_object()?;
    if !word(id, 128)
        || id.contains('+')
        || id.bytes().any(|b| b.is_ascii_uppercase())
        || !word(version, 128)
        || name.trim().is_empty()
        || name.chars().count() > 160
        || fault::scrub(name) != name
        || name.chars().any(|c| !c.is_alphanumeric() && !" ._-+()".contains(c))
        || v["description"].as_str()?.chars().count() > 4096
    {
        return None;
    }
    let native = dist.get("binary").and_then(|b| b.get(target));
    let npm = dist.get("npx").and_then(|n| package(n, true));
    let uv = dist.get("uvx").and_then(|u| package(u, false));
    let packages: Vec<_> =
        [npm.map(|s| format!("npx {s}")), uv.map(|s| format!("uvx {s}"))].into_iter().flatten().collect();
    if packages.is_empty() && !dist.get("binary").is_some_and(Value::is_object) {
        return None;
    }
    // These IDs can only lead to the built-in provider's own setup. Never look up an
    // executable named by a remote entry, including one masquerading as a known provider.
    let built_in = known.iter().find(|p| {
        p.id == id
            || npm.is_some_and(|spec| {
                p.install.as_deref().and_then(|s| s.strip_prefix("npm install -g "))
                    == spec.rsplit_once('@').map(|(n, _)| n)
            })
    });
    Some(AcpEntry {
        id: id.into(),
        name: name.into(),
        version: version.into(),
        target: target.into(),
        packages,
        download: native.and_then(binary).filter(|_| id.len() <= 48),
        provider_id: built_in.map(|p| p.id.clone()),
        installed: false,
        revision: hex::encode(Sha256::digest(serde_json::to_vec(&(target, v)).ok()?)),
    })
}

pub(super) fn parse(bytes: &[u8], target: &str, known: &[Program]) -> Result<Vec<AcpEntry>> {
    if bytes.len() > LIMIT {
        return Err(bad());
    }
    let root: Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
    let rows = root["agents"].as_array().filter(|rows| rows.len() <= 1000).ok_or_else(bad)?;
    let mut seen = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    for id in rows.iter().filter_map(|v| v["id"].as_str()) {
        if !seen.insert(id) {
            ambiguous.insert(id);
        }
    }
    Ok(rows
        .iter()
        .filter_map(|v| entry(v, target, known))
        .filter(|e| !ambiguous.contains(e.id.as_str()))
        .collect())
}
