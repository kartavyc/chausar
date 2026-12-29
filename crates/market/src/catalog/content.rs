//! What each kind of package carries besides its manifest, read strictly.

use super::package::{self, Package, PackageKind};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// `agent.yaml`: a teammate's profile. Its instructions are in `instructions.md`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketAgentFile")]
pub struct AgentFile {
    pub name: String,
    pub role: String,
    pub description: String,
    #[serde(default)]
    pub personality: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    /// Tools by name or `area.*`. Empty is everything Chausar has.
    pub tools: Vec<String>,
    /// Requires a restricted template.json, even when no skills are selected.
    #[serde(default)]
    pub template: bool,
}

/// `server.yaml`: a standard MCP server.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketServerFile")]
pub struct ServerFile {
    /// Short name used in its tools' names.
    pub name: String,
    /// The `mcp.add` transport, exactly as Chausar stores it.
    pub transport: Value,
    /// `none`, `oauth` (signing in through the browser) or `token`.
    #[serde(default = "no_sign_in")]
    pub sign_in: String,
    /// Values the owner types when installing, put into the program's environment or a header.
    #[serde(default)]
    pub values: Vec<ServerValue>,
    /// Its tools as its makers document them.
    #[serde(default)]
    pub tools: ServerTools,
    /// The package a program fetches when it starts, with its registry, such as `npm @scope/name@1.2.3`.
    #[serde(default)]
    pub fetches: Option<String>,
}
fn no_sign_in() -> String {
    "none".into()
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "MarketServerValue")]
pub struct ServerValue {
    /// Environment variable or header name.
    pub name: String,
    pub question: String,
    #[serde(default)]
    pub secret: bool,
    /// For a header, the text before the value, such as `Bearer `.
    #[serde(default)]
    pub prefix: Option<String>,
    /// `env` (default), `header` or `arg`.
    #[serde(default)]
    pub put: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[schemars(rename = "MarketServerTools")]
pub struct ServerTools {
    pub reads: Vec<String>,
    pub changes: Vec<String>,
    pub sends: Vec<String>,
    pub deletes: Vec<String>,
    pub runs_code: Vec<String>,
    /// Tools that move or spend money.
    pub spends: Vec<String>,
}

fn need<'a>(p: &'a Package, file: &str) -> Result<&'a str> {
    p.files
        .get(file)
        .map(String::as_str)
        .ok_or_else(|| Error::invalid(format!("A {} package needs {file}.", p.manifest.kind.as_str())))
}
fn yaml<T: serde::de::DeserializeOwned>(file: &str, text: &str) -> Result<T> {
    let de = serde_norway::Deserializer::from_str(text);
    serde_path_to_error::deserialize(de)
        .map_err(|e| Error::invalid(format!("{file}, {}: {}", e.path(), e.inner())))
}
fn json<T: serde::de::DeserializeOwned>(file: &str, text: &str) -> Result<T> {
    let mut de = serde_json::Deserializer::from_str(text);
    serde_path_to_error::deserialize(&mut de)
        .map_err(|e| Error::invalid(format!("{file}, {}: {}", e.path(), e.inner())))
}

pub fn agent(p: &Package) -> Result<(AgentFile, String)> {
    let mut a: AgentFile = yaml("agent.yaml", need(p, "agent.yaml")?)?;
    if a.template && a.icon.as_deref().is_some_and(|icon| !super::agent_template::portable_icon(icon)) {
        a.icon = None;
    }
    if a.template != p.files.contains_key(super::agent_template::FILE) {
        return Err(Error::invalid(
            "Check the agent, its assigned text skills and its paused routines before sharing.",
        ));
    }
    let instructions = need(p, "instructions.md")?.trim().to_string();
    if a.name.trim().is_empty() || instructions.is_empty() {
        return Err(Error::invalid("An agent package needs a name and instructions."));
    }
    Ok((a, instructions))
}
pub fn skill(p: &Package) -> Result<&str> {
    need(p, "SKILL.md")
}
/// The skill's other files, by path inside the skill.
pub fn skill_files(p: &Package) -> Vec<Value> {
    p.files
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "SKILL.md" | "package.yaml" | "package.sig" | "README.md"))
        .map(|(k, v)| serde_json::json!({"path": k, "text": v}))
        .collect()
}
/// The workflow file as `workflows.import` takes it.
pub fn workflow(p: &Package) -> Result<Value> {
    let v: Value = json("workflow.json", need(p, "workflow.json")?)?;
    if v["format"] != "chausar.workflow" || v["definition"]["nodes"].as_array().is_none() {
        return Err(Error::invalid("workflow.json is not a Chausar workflow file."));
    }
    Ok(v)
}
/// `{title, pages}` as `dashboards.save` takes it.
pub fn dashboard(p: &Package) -> Result<Value> {
    let v: Value = json("dashboard.json", need(p, "dashboard.json")?)?;
    if v["title"].as_str().is_none() || v["pages"].as_array().is_none_or(Vec::is_empty) {
        return Err(Error::invalid("dashboard.json needs a title and pages."));
    }
    super::tables::check(&v)?;
    Ok(v)
}
pub fn server(p: &Package) -> Result<ServerFile> {
    let s: ServerFile = yaml("server.yaml", need(p, "server.yaml")?)?;
    let ok = s.transport.get("kind").and_then(Value::as_str).is_some_and(|k| k == "stdio" || k == "http");
    if !ok {
        return Err(Error::invalid("server.yaml needs a transport of kind stdio or http."));
    }
    let http = s.transport["kind"] == "http";
    let destinations = &s.transport[if http { "headers" } else { "env" }];
    if (!destinations.is_null() && !destinations.is_object())
        || !matches!(s.sign_in.as_str(), "none" | "token" | "oauth")
    {
        return Err(Error::invalid("Check the server’s input names and where each value goes."));
    }
    let mut names = std::collections::BTreeSet::new();
    for value in &s.values {
        let put = value.put.as_deref().unwrap_or("env");
        let valid = match put {
            "arg" => !http && !value.secret && s.transport["args"].is_array(),
            "header" => http && reqwest::header::HeaderName::from_bytes(value.name.as_bytes()).is_ok(),
            "env" => !http && !value.name.contains(['=', '\0']),
            _ => false,
        };
        let duplicate = put != "arg"
            && destinations
                .as_object()
                .is_some_and(|map| map.keys().any(|key| key.eq_ignore_ascii_case(&value.name)));
        if !valid
            || duplicate
            || value.name.trim().is_empty()
            || !names.insert(value.name.to_ascii_lowercase())
        {
            return Err(Error::invalid("Check the server’s input names and where each value goes."));
        }
    }
    Ok(s)
}

/// Updating listing text or documented tools keeps the configured server intact.
/// Never copy vault values, grants or a tool selection to a different destination.
pub fn same_setup(old: &Package, new: &Package) -> Result<bool> {
    let a = server(old)?;
    let b = server(new)?;
    Ok(old.manifest.needs.packages == new.manifest.needs.packages
        && a.name == b.name
        && a.transport == b.transport
        && a.sign_in == b.sign_in
        && a.values == b.values)
}

pub const SETUP_CHANGED: &str =
    "The server setup changed. Review the new setup, then remove and reinstall to switch.";

/// The words in a package that someone or an agent will read, with the file they are in, for
/// checking. Everything is text, so this is every file.
pub fn texts(p: &Package) -> &BTreeMap<String, String> {
    &p.files
}

/// Read the kind's own files, so a package that cannot be installed fails before it is shown as one.
pub fn check(p: &Package) -> Result<()> {
    match p.manifest.kind {
        PackageKind::Agent => {
            agent(p)?;
            super::agent_template::read(p).map(|_| ())
        }
        PackageKind::Skill => skill(p).map(|_| ()),
        PackageKind::Workflow => workflow(p).map(|_| ()),
        PackageKind::Dashboard => dashboard(p).map(|_| ()),
        PackageKind::Mcp => server(p).map(|_| ()),
        PackageKind::Playbook => playbook(p),
        _ => Ok(()),
    }
}

/// Package metadata stays in the signed edition. Only its contents belong to the playbook.
pub(super) fn playbook_files(p: &Package) -> BTreeMap<String, String> {
    p.files
        .iter()
        .filter(|(k, _)| k.as_str() != package::MANIFEST && k.as_str() != package::SIGNATURE)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// A business someone shared is read by the same playbook reader as the ones Chausar ships.
fn playbook(p: &Package) -> Result<()> {
    let files = playbook_files(p);
    let mut r = crate::report::Report::default();
    let read = crate::load::load(&files, &mut r);
    let first = r.problems.iter().find(|x| x.level == crate::report::Level::Error);
    match (read, first) {
        (Some(_), None) => Ok(()),
        (_, Some(x)) => Err(Error::invalid(format!("{}: {}", x.file, x.message))
            .recovery("Ask whoever shared it for a corrected copy.")),
        (None, None) => Err(Error::invalid("The business in this file could not be read.")),
    }
}
