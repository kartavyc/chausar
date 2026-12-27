//! Import MCP servers the owner already set up in other apps, on request only.

use crate::mcp::{self, McpAdd, Transport};
use chausar_kernel::op::Registry;
use chausar_kernel::{Ctx, Effect, Error, Op, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum App {
    ClaudeDesktop,
    ClaudeCode,
    Cursor,
    VsCode,
    Windsurf,
}

impl App {
    pub fn path(self) -> Option<PathBuf> {
        let home = std::env::home_dir()?;
        Some(match self {
            App::ClaudeDesktop if cfg!(target_os = "macos") => {
                home.join("Library/Application Support/Claude/claude_desktop_config.json")
            }
            App::ClaudeDesktop if cfg!(windows) => {
                PathBuf::from(std::env::var_os("APPDATA")?).join("Claude/claude_desktop_config.json")
            }
            App::ClaudeDesktop => home.join(".config/Claude/claude_desktop_config.json"),
            App::ClaudeCode => home.join(".claude.json"),
            App::Cursor => home.join(".cursor/mcp.json"),
            App::VsCode if cfg!(target_os = "macos") => {
                home.join("Library/Application Support/Code/User/mcp.json")
            }
            App::VsCode => home.join(".config/Code/User/mcp.json"),
            App::Windsurf => home.join(".codeium/windsurf/mcp_config.json"),
        })
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct McpImport {
    /// Which app's settings to read.
    #[serde(default)]
    pub app: Option<App>,
    /// Or a settings file anywhere.
    #[serde(default)]
    pub path: Option<String>,
    /// Only look; add nothing.
    #[serde(default)]
    pub preview: bool,
    /// Add only these (by name). Empty means all that are new.
    #[serde(default)]
    pub names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Found {
    pub name: String,
    pub kind: String,
    /// Program or address, without secret values.
    pub target: String,
    /// Names of environment variables or headers that will be kept in the vault.
    pub secrets: Vec<String>,
    /// A server with the same name is already added.
    pub exists: bool,
    pub added: bool,
}

/// Read the `mcpServers` (or VS Code `servers`) map from a settings document.
pub fn parse(doc: &Value) -> Vec<(String, Transport)> {
    let map = doc.get("mcpServers").or_else(|| doc.get("servers")).and_then(Value::as_object);
    let Some(map) = map else { return vec![] };
    let strings = |v: Option<&Value>| -> BTreeMap<String, String> {
        v.and_then(Value::as_object)
            .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for (name, s) in map {
        if s.get("disabled").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let t = if let Some(cmd) = s.get("command").and_then(Value::as_str) {
            Transport::Stdio {
                command: cmd.into(),
                args: s
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
                env: strings(s.get("env")),
                cwd: s.get("cwd").and_then(Value::as_str).map(str::to_string),
            }
        } else if let Some(url) = s.get("url").or_else(|| s.get("serverUrl")).and_then(Value::as_str) {
            Transport::Http {
                url: url.into(),
                headers: strings(s.get("headers")),
                legacy_sse: s.get("type").and_then(Value::as_str) == Some("sse"),
            }
        } else {
            continue;
        };
        out.push((name.clone(), t));
    }
    out
}

pub fn run(ctx: &Ctx, i: McpImport) -> Result<Vec<Found>> {
    if !i.preview {
        ctx.read(|db| mcp::restrictions::require_personal(db, ctx.workspace()?))?;
    }
    let path = match (&i.path, i.app) {
        (Some(p), _) => PathBuf::from(p),
        (None, Some(a)) => {
            a.path().ok_or_else(|| Error::invalid("That app's settings are not on this computer."))?
        }
        (None, None) => return Err(Error::invalid("Choose an app or a settings file to import from.")),
    };
    if path.canonicalize().is_ok_and(|p| crate::mcp_launch::database_file(&p)) {
        return Err(Error::invalid("That settings file is not valid JSON."));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| {
        Error::new(chausar_kernel::Code::NotFound, "There is no MCP settings file there.")
            .detail(format!("{}: {e}", path.display()))
    })?;
    let doc: Value =
        serde_json::from_str(&text).map_err(|_| Error::invalid("That settings file is not valid JSON."))?;
    let ws = ctx.workspace()?.to_string();
    let existing: Vec<String> = ctx.read(|db| mcp::list(db, &ws))?.into_iter().map(|s| s.title).collect();
    let origin = format!(
        "import:{}",
        i.app.map_or("file".to_string(), |a| chausar_kernel::enum_str(&a).unwrap_or_default())
    );
    let found = parse(&doc);
    let known = |name: &str| existing.iter().any(|e| e.eq_ignore_ascii_case(name.trim()));
    let selected = |name: &String| i.names.is_empty() || i.names.contains(name);
    if !i.preview {
        // Check all selected settings before saving any. A flagged entry must never be
        // echoed back in a warning or leak credentials through an approval or listing.
        for (name, transport) in &found {
            if selected(name) && !known(name) {
                mcp::check_transport(transport)?;
            }
        }
    }
    let mut out = Vec::new();
    for (name, t) in found {
        let (kind, target, secrets) = match &t {
            Transport::Stdio { command, env, .. } => (
                "stdio",
                if std::path::Path::new(command).is_absolute() && std::path::Path::new(command).is_file() {
                    command.clone()
                } else {
                    command.split_whitespace().next().unwrap_or_default().to_owned()
                },
                env.keys().cloned().collect(),
            ),
            Transport::Http { url, headers, legacy_sse } => (
                if *legacy_sse { "sse" } else { "http" },
                url::Url::parse(url)
                    .ok()
                    .filter(|u| matches!(u.scheme(), "http" | "https"))
                    .map(|u| u.origin().ascii_serialization())
                    .unwrap_or_default(),
                headers.keys().cloned().collect(),
            ),
        };
        let mut exists = known(&name);
        let mut added = false;
        if !i.preview && !exists && selected(&name) {
            added = mcp::insert(
                ctx,
                McpAdd { name: name.clone(), transport: t, origin: Some(origin.clone()) },
                true,
            )?
            .is_some();
            exists = !added;
        }
        out.push(Found { name, kind: kind.into(), target, secrets, exists, added });
    }
    Ok(out)
}

pub fn register(o: &mut Registry) {
    o.add(
        Op::new(Effect::Admin, "mcp.import", "Import MCP servers from another app")
            .describe("Read MCP server settings from Claude Desktop, Claude Code, Cursor, VS Code, Windsurf or a file, and add them. Use preview to look first.")
            .ui_only(),
        |c: Ctx, i: McpImport| async move { run(&c, i) },
    );
}
