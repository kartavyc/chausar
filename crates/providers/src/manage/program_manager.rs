//! Read-only discovery of installed AI CLIs, path overrides, Hermes environment,
//! and Antigravity local callback availability.
//!
//! Never accepts arbitrary download URLs or modifies isolated CLI homes. Managed binary
//! downloads remain strictly checksum-pinned through `codex_program` and `opencode_program`.

use crate::acp::{antigravity, catalog, hermes};
use crate::{claude, codex, paths};
use chausar_kernel::{Code, Ctx, Empty, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Serialize;

const KNOWN_CLI_IDS: &[&str] = &[
    "codex",
    "claude",
    "opencode",
    "antigravity",
    "cursor",
    "cline",
    "kimi",
    "devin",
    "copilot",
    "vibe",
    "grok",
    "hermes",
];

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ManagedProgramStatus {
    pub id: String,
    pub name: String,
    pub system_path: Option<String>,
    pub path_env: Option<String>,
    pub free_models: bool,
    pub sign_in_command: Option<String>,
    pub install_command: Option<String>,
    /// True for programs whose checksum-pinned copies are managed by Chausar itself.
    pub managed_downloads_supported: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScannedAcpAgent {
    pub id: String,
    pub name: String,
    pub found: bool,
    pub executable: Option<String>,
    pub path_env: Option<String>,
    pub free_models: bool,
    pub sign_in: Option<String>,
}

fn host_owner_only(c: &Ctx) -> Result<()> {
    if !c.is_host_owner()
        || c.is_local_script()
        || c.model_request().is_some()
        || c.approval().is_some()
        || c.is_optional_fetch()
    {
        return Err(Error::new(Code::Denied, "Only the host owner can inspect local AI programs."));
    }
    Ok(())
}

fn system_path_for(id: &str, known: &[catalog::Program]) -> Option<String> {
    match id {
        "codex" => paths::find("codex")
            .or_else(|| paths::find("/Applications/Codex.app/Contents/Resources/codex"))
            .map(|p| p.display().to_string()),
        "claude" => paths::find("claude").map(|p| p.display().to_string()),
        _ => known
            .iter()
            .find(|p| p.id == id)
            .and_then(|p| p.binaries.iter().find_map(|b| paths::find(b)))
            .map(|p| p.display().to_string()),
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("providers.managed_programs", "Show local AI programs")
            .describe("Lists every supported AI CLI, its installed path, path override env var, sign-in command and whether Chausar manages pinned downloads for it.")
            .ui_only().discover_when(Ctx::is_host_owner)
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            let known = catalog::known();
            let mut out = Vec::with_capacity(KNOWN_CLI_IDS.len());
            for id in KNOWN_CLI_IDS {
                let acp = known.iter().find(|p| p.id == *id);
                let (name, path_env, free_models, sign_in_command, install_command) = match *id {
                    "codex" => (
                        codex::NAME.to_string(),
                        Some("CHAUSAR_CODEX_PATH".into()),
                        false,
                        Some("codex login".into()),
                        Some("npm install -g @openai/codex".into()),
                    ),
                    "claude" => (
                        claude::NAME.to_string(),
                        Some("CHAUSAR_CLAUDE_PATH".into()),
                        false,
                        Some("claude login".into()),
                        Some("npm install -g @anthropic-ai/claude-code".into()),
                    ),
                    _ => (
                        acp.map_or_else(|| (*id).to_string(), |p| p.name.clone()),
                        acp.and_then(|p| p.path_env.clone()),
                        acp.is_some_and(|p| p.free_models),
                        acp.and_then(|p| p.sign_in.clone()),
                        acp.and_then(|p| p.install.clone()),
                    ),
                };
                out.push(ManagedProgramStatus {
                    id: (*id).into(),
                    name,
                    system_path: system_path_for(id, &known),
                    path_env,
                    free_models,
                    sign_in_command,
                    install_command,
                    managed_downloads_supported: cfg!(all(target_os="macos", any(target_arch="aarch64", target_arch="x86_64"))) && matches!(*id, "codex" | "opencode"),
                });
            }
            Ok::<Vec<ManagedProgramStatus>, Error>(out)
        },
    );

    s.ops.add(
        Op::read("providers.scan_acp_agents", "Scan this computer for installed ACP agents")
            .describe("Checks PATH and CHAUSAR_*_PATH overrides for installed ACP-speaking programs without starting any process.")
            .ui_only().discover_when(Ctx::is_host_owner)
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            let known = catalog::known();
            let mut out = Vec::with_capacity(known.len());
            for p in known {
                let found_path = p.binaries.iter().find_map(|b| paths::find(b)).map(|x| x.display().to_string());
                out.push(ScannedAcpAgent {
                    id: p.id,
                    name: p.name,
                    found: found_path.is_some(),
                    executable: found_path,
                    path_env: p.path_env,
                    free_models: p.free_models,
                    sign_in: p.sign_in,
                });
            }
            Ok::<Vec<ScannedAcpAgent>, Error>(out)
        },
    );

    s.ops.add(
        Op::read("providers.hermes_environment", "Inspect the local Hermes Agent setup")
            .describe("Reads the user's Hermes home folder read-only for SOUL.md, memories, and skills without copying credentials.")
            .ui_only().discover_when(Ctx::is_host_owner)
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            Ok::<hermes::HermesEnvironment, Error>(hermes::inspect_environment(None))
        },
    );

    s.ops.add(
        Op::read("providers.antigravity_callback_check", "Check if local Antigravity sign-in is available")
            .describe("Checks whether this computer can run a local browser loopback callback for Antigravity CLI sign-in.")
            .ui_only().discover_when(Ctx::is_host_owner)
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            host_owner_only(&c)?;
            antigravity::ensure_local_callback_available()?;
            Ok::<bool, Error>(true)
        },
    );
}
