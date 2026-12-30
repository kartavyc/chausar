//! Programs known to speak the Agent Client Protocol. Adding one is adding a row.
//!
//! Start arguments are those of the public registry (cdn.agentclientprotocol.com/registry), install
//! and sign-in commands those of each maker's own documentation, both read on 2026-12-16. What could
//! not be confirmed is left out, and the owner gets the link instead. The same goes for the addresses
//! of their services: a program that asks for another one is refused, and the owner is told which.

/// One program, from the table below or described by the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub id: String,
    pub name: String,
    /// Looked for in this order, by name or full path.
    pub binaries: Vec<String>,
    pub args: Vec<String>,
    pub install: Option<String>,
    pub help: Option<String>,
    pub sign_in: Option<String>,
    /// Addresses of its service, with those the owner added. Shut in, it reaches no others.
    pub hosts: Vec<String>,
    /// Environment variable that overrides the executable path for this program.
    pub path_env: Option<String>,
    /// Whether this program exposes free models without requiring a paid key.
    pub free_models: bool,
    /// It works through a background service of its own, which Chausar did not start and cannot
    /// shut in.
    pub elsewhere: bool,
}

struct Row {
    id: &'static str,
    name: &'static str,
    binaries: &'static [&'static str],
    args: &'static [&'static str],
    install: &'static str,
    help: &'static str,
    sign_in: &'static str,
    hosts: &'static [&'static str],
    path_env: &'static str,
    free_models: bool,
    elsewhere: bool,
}

#[rustfmt::skip]
const KNOWN: &[Row] = &[
    Row { id: "gemini-cli", name: "Gemini CLI", binaries: &["gemini"], args: &["--acp"],
        install: "npm install -g @google/gemini-cli", help: "https://github.com/google-gemini/gemini-cli",
        sign_in: "gemini", hosts: &["generativelanguage.googleapis.com", "cloudcode-pa.googleapis.com", "oauth2.googleapis.com", "www.googleapis.com"],
        path_env: "CHAUSAR_GEMINI_CLI_PATH", free_models: true, elsewhere: false },
    // Unlike Gemini CLI, only the explicit executable below is eligible.
    Row { id: super::antigravity::ID, name: "Antigravity CLI", binaries: &[], args: &["acp"],
        install: "", help: "https://github.com/google-antigravity/antigravity-cli/releases", sign_in: "",
        hosts: &["cloudcode-pa.googleapis.com", "daily-cloudcode-pa.googleapis.com", "oauth2.googleapis.com"],
        path_env: "CHAUSAR_ANTIGRAVITY_PATH", free_models: false, elsewhere: false },
    Row { id: "opencode", name: "OpenCode", binaries: &["opencode"], args: &["acp"],
        install: "curl -fsSL https://opencode.ai/v2/install | bash", help: "https://opencode.ai/docs/",
        sign_in: "opencode auth login", hosts: &[],
        path_env: "CHAUSAR_OPENCODE_PATH", free_models: true, elsewhere: true },
    Row { id: super::cursor::ID, name: "Cursor", binaries: &["cursor-agent"], args: &["acp"],
        install: "", help: "https://cursor.com/docs/cli/acp", sign_in: "cursor-agent",
        hosts: &["*.cursor.sh", "cursor.com", "*.cursor.com"],
        path_env: "CHAUSAR_CURSOR_PATH", free_models: true, elsewhere: false },
    Row { id: super::grok::ID, name: "Grok", binaries: &["grok"], args: &["--no-auto-update", "agent", "stdio"],
        install: "npm install -g @xai-official/grok", help: "https://docs.grok.com/build/overview",
        sign_in: "grok login", hosts: &["cli-chat-proxy.grok.com", "auth.x.ai", "api.x.ai"],
        path_env: "CHAUSAR_GROK_PATH", free_models: false, elsewhere: false },
    Row { id: "cline", name: "Cline", binaries: &["cline"], args: &["--acp"],
        install: "npm install -g cline", help: "https://docs.cline.bot/cline-cli/cli-reference",
        sign_in: "cline auth", hosts: &[],
        path_env: "CHAUSAR_CLINE_PATH", free_models: true, elsewhere: false },
    Row { id: "kimi", name: "Kimi", binaries: &["kimi"], args: &["acp"],
        install: "npm install -g @moonshot-ai/kimi-code",
        help: "https://moonshotai.github.io/kimi-code/en/guides/getting-started",
        sign_in: "kimi", hosts: &[],
        path_env: "CHAUSAR_KIMI_PATH", free_models: false, elsewhere: false },
    Row { id: "copilot", name: "GitHub Copilot", binaries: &["copilot"], args: &["--acp"],
        install: "npm install -g @github/copilot", help: "https://github.com/github/copilot-cli",
        sign_in: "copilot login", hosts: &["github.com", "api.github.com", "*.githubcopilot.com"],
        path_env: "CHAUSAR_COPILOT_PATH", free_models: true, elsewhere: false },
    Row { id: "vibe", name: "Mistral Vibe", binaries: &["vibe-acp"], args: &[],
        install: "curl -LsSf https://mistral.ai/vibe/install.sh | bash", help: "https://github.com/mistralai/mistral-vibe",
        sign_in: "vibe", hosts: &["api.mistral.ai"],
        path_env: "CHAUSAR_VIBE_PATH", free_models: false, elsewhere: false },
    Row { id: "devin", name: "Devin", binaries: &["devin"], args: &["acp"],
        install: "npm install -g devin", help: "https://github.com/CognitionAI/devin-cli",
        sign_in: "devin auth login", hosts: &[],
        path_env: "CHAUSAR_DEVIN_PATH", free_models: false, elsewhere: false },
    Row { id: "hermes", name: "Hermes", binaries: &["hermes"], args: &["acp"],
        install: "curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash",
        help: "https://github.com/NousResearch/hermes-agent", sign_in: "hermes setup",
        hosts: &[],
        path_env: "CHAUSAR_HERMES_PATH", free_models: false, elsewhere: true },
    Row { id: "goose", name: "Goose", binaries: &["goose"], args: &["acp"],
        install: "", help: "https://github.com/block/goose", sign_in: "goose configure", hosts: &[],
        path_env: "CHAUSAR_GOOSE_PATH", free_models: false, elsewhere: false },
    Row { id: "qwen", name: "Qwen Code", binaries: &["qwen"], args: &["--acp"],
        install: "npm install -g @qwen-code/qwen-code", help: "https://github.com/QwenLM/qwen-code",
        sign_in: "qwen", hosts: &[],
        path_env: "CHAUSAR_QWEN_PATH", free_models: true, elsewhere: false },
];

pub fn known() -> Vec<Program> {
    let words = |w: &[&str]| w.iter().map(|w| w.to_string()).collect();
    let maybe = |t: &str| (!t.is_empty()).then(|| t.to_string());
    let program = |r: &Row| {
        let mut binaries: Vec<String> = if r.id == super::antigravity::ID {
            super::antigravity::executable(std::env::var("CHAUSAR_ANTIGRAVITY_PATH").ok().as_deref())
                .into_iter()
                .collect()
        } else {
            let mut list = Vec::new();
            if let Ok(override_path) = std::env::var(r.path_env) {
                let trimmed = override_path.trim();
                if !trimmed.is_empty() && std::path::Path::new(trimmed).is_absolute() {
                    list.push(trimmed.to_string());
                }
            }
            list.extend(words(r.binaries));
            list
        };
        binaries.dedup();
        Program {
            id: r.id.into(),
            name: r.name.into(),
            binaries,
            args: words(r.args),
            install: maybe(r.install),
            help: maybe(r.help),
            sign_in: maybe(r.sign_in),
            hosts: words(r.hosts),
            path_env: maybe(r.path_env),
            free_models: r.free_models,
            elsewhere: r.elsewhere,
        }
    };
    KNOWN.iter().map(program).collect()
}
impl Program {
    /// Any other program that speaks the protocol, as the owner described it.
    pub fn custom(id: &str, name: &str, command: &str, args: &[String]) -> Self {
        let file = std::path::Path::new(command).file_stem().and_then(|f| f.to_str()).unwrap_or_default();
        // One from the table under another name is still that one.
        let same = KNOWN.iter().find(|r| r.binaries.iter().any(|b| b.eq_ignore_ascii_case(file)));
        Program {
            id: id.into(),
            name: name.into(),
            binaries: vec![command.into()],
            args: args.to_vec(),
            install: None,
            help: None,
            sign_in: None,
            hosts: same.map_or_else(Vec::new, |r| r.hosts.iter().map(|h| h.to_string()).collect()),
            path_env: same.map(|r| r.path_env.to_string()),
            free_models: same.is_some_and(|r| r.free_models),
            elsewhere: same.is_some_and(|r| r.elsewhere),
        }
    }
}
