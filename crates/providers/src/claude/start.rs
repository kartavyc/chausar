//! How Claude Code is started: what it may use, where it may work, and how it reaches Chausar.

use super::stream::SERVER;
use crate::jail;
use crate::manage::prompt_cache::CacheMode;
use crate::private::Private;
use crate::process::Launch;
use crate::runtime::*;
use chausar_kernel::Result;
use serde_json::{Value, json};
use std::path::Path;

/// The folders it may work in, what it may run, and nothing from the owner's own setup.
///
/// Both its file tools and its commands read only the work folder, what was attached and the usual
/// programs. The rest of the owner's home stays shut, and so does this computer's network, where
/// Chausar's own address is.
fn settings(req: &TurnRequest, attached: Option<&Path>, private: &Path) -> Value {
    let mut allow = Vec::new();
    if req.mcp.is_some() {
        allow.push(format!("mcp__{SERVER}"));
    }
    if req.network && req.own_tools {
        allow.extend(["WebFetch".to_string(), "WebSearch".into()]);
    }
    let here = ["localhost", "127.0.0.1", "[::1]", "0.0.0.0"];
    let mut deny: Vec<String> = here.iter().map(|h| format!("WebFetch(domain:{h})")).collect();
    if !req.own_tools {
        // `--tools ""` already takes them away. This holds should a release bring one back.
        deny.extend(tools(true, true).split(',').map(String::from));
    }
    let mut s = json!({
        "permissions": {
            "allow": allow,
            "deny": deny,
            "blockReadsOutsideWorkingDirectories": true,
            "blockWritesOutsideWorkingDirectories": true,
        },
        "disableAllHooks": true,
        "autoMemoryEnabled": false,
        // Only the profile can supply standing instructions, including when resuming.
        "claudeMdExcludes": ["**/CLAUDE.md", "**/CLAUDE.local.md"],
    });
    if !cfg!(windows) {
        let mut open: Vec<&Path> = vec![&req.cwd];
        open.extend(attached);
        open.extend(req.extra_dirs.iter().map(|d| d.as_path()));
        let (tools, closed) = (jail::tools(), jail::closed());
        open.extend(tools.iter().map(|d| d.as_path()));
        let home = std::env::home_dir();
        let shut: Vec<&Path> = home.iter().chain(&closed).map(|d| d.as_path()).chain([private]).collect();
        s["sandbox"] = json!({
            "enabled": true,
            "failIfUnavailable": true,
            "allowUnsandboxedCommands": false,
            "autoAllowBashIfSandboxed": req.own_tools && may_run_commands(&req.cwd),
            "filesystem": {
                "allowWrite": if req.own_tools { json!(req.extra_dirs) } else { json!([]) },
                "denyRead": shut,
                "allowRead": open,
            },
            "network": { "allowedDomains": [], "strictAllowlist": true },
        });
    }
    s
}

/// Claude Code's own tools, by name: others can publish pages, schedule work in the cloud or
/// upload files, past Chausar's approvals, and new ones appear with every release.
fn tools(network: bool, commands: bool) -> String {
    let mut t = vec!["Read", "Edit", "Write", "NotebookEdit", "Glob", "Grep", "TodoWrite"];
    if commands {
        t.push("Bash");
    }
    if network {
        t.extend(["WebFetch", "WebSearch"]);
    }
    t.join(",")
}
/// Windows has no sandbox. And with signs in the path that stand for other names, Claude Code
/// leaves its block on reading off for commands.
fn may_run_commands(cwd: &Path) -> bool {
    !cfg!(windows) && !cwd.to_string_lossy().contains(['*', '?', '[', ']'])
}

pub(super) fn prompt_cache(program: &mut Launch, mode: CacheMode) {
    if mode == CacheMode::OneHour {
        program.env.push(("ENABLE_PROMPT_CACHING_1H".into(), "1".into()));
    }
}

pub fn launch(
    mut l: Launch,
    req: &TurnRequest,
    resume: Option<&str>,
    attached: Option<&Path>,
    private: &Private,
) -> Result<Launch> {
    let mut arg = |a: &[&str]| l.args.extend(a.iter().map(|a| a.to_string()));
    arg(&["-p", "--input-format", "stream-json", "--output-format", "stream-json"]);
    arg(&["--verbose", "--include-partial-messages"]);
    arg(&["--setting-sources", "", "--strict-mcp-config"]);
    // Permissions come from this turn even when Claude is given an earlier session ID.
    let mode = if req.own_tools { "acceptEdits" } else { "default" };
    arg(&["--permission-mode", mode, "--permission-prompts", "none"]);
    arg(&[
        "--tools",
        &if req.own_tools { tools(req.network, may_run_commands(&req.cwd)) } else { String::new() },
    ]);
    let settings = settings(req, attached, private.path()).to_string();
    arg(&["--settings", &private.put("settings.json", &settings)?]);
    if let Some(m) = &req.mcp {
        // In a file, because the command line is visible to every program on the computer.
        let server = json!({
            "type": "http", "url": m.url, "headers": { "Authorization": format!("Bearer {}", m.token) }
        });
        let config = json!({ "mcpServers": { SERVER: server } }).to_string();
        arg(&["--mcp-config", &private.put("tools.json", &config)?]);
    }
    // Only the stable, trusted part goes before the transcript. The file is private to
    // this process, even for an identical prompt. Never append it to the user message.
    if !req.system.is_empty() {
        arg(&["--append-system-prompt-file", &private.put("instructions.md", &req.system)?]);
    }
    // A cleared profile must not recover the previous instructions on resume or /compact.
    if !req.system.is_empty() || resume.is_some() {
        arg(&["--system-prompt-snapshot", "off"]);
    }
    if let Some(m) = &req.model {
        arg(&["--model", m]);
    }
    if let Some(e) = req.effort {
        let name = match e {
            Effort::Minimal | Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Max => "max",
        };
        arg(&["--effort", name]);
    }
    if let Some(s) = &req.output_schema {
        let mut s = s.clone();
        if let Some(o) = s.as_object_mut() {
            o.remove("$schema"); // its checker knows only its own version
        }
        arg(&["--json-schema", &s.to_string()]);
    }
    for d in req.extra_dirs.iter().map(|d| d.as_path()).chain(attached) {
        arg(&["--add-dir", &d.to_string_lossy()]);
    }
    if let Some(id) = resume {
        arg(&["--resume", id]);
    }
    l.cwd = Some(req.cwd.clone());
    for (k, v) in [
        ("DISABLE_AUTOUPDATER", "1"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD", "0"),
        ("CLAUDE_CODE_ENABLE_TASKS", "0"), // plans as one list, which we can show
        ("CLAUDE_CODE_STARTUP_FAILURE_RESULTS", "1"),
        ("MCP_TOOL_TIMEOUT", "86400000"),
        ("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", "86400000"),
    ] {
        l.env.push((k.into(), v.into()));
    }
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_hour_choice_adds_a_cache_override_to_the_child() {
        let mut next = Launch::new("fixture", &[]);
        prompt_cache(&mut next, CacheMode::Default);
        assert!(next.env.is_empty());
        let mut longer = next.clone();
        prompt_cache(&mut longer, CacheMode::OneHour);
        assert_eq!(longer.env, [("ENABLE_PROMPT_CACHING_1H".to_string(), "1".to_string())]);
        assert!(next.env.is_empty());
    }
}
