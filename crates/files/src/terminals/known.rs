//! What programs and files are called, as far as a command line is read.

use super::words::Word;
use std::path::{Path, PathBuf};

pub(super) const WRAPPERS: &[&str] =
    &["env", "time", "nohup", "exec", "command", "nice", "setsid", "stdbuf", "timeout", "sudo", "caffeinate"];
pub(super) const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];
pub(super) const INTERPRETERS: &[&str] = &[
    "python",
    "python3",
    "node",
    "ruby",
    "perl",
    "php",
    "deno",
    "bun",
    "lua",
    "Rscript",
    "osascript",
    "swift",
    "awk",
    "gawk",
    "sed",
];
pub(super) const RUNS_OTHERS: &[&str] = &[
    "cargo", "go", "pip", "pip3", "git", "brew", "docker", "cmake", "gradle", "mvn", "rake", "just", "task",
    "bundle", "poetry", "uv", "xargs", "find", "parallel", "watch", "ssh", "npx", "pnpx", "tsx", "ts-node",
    "eval",
];
pub(super) const SYSTEM_DIRS: &[&str] =
    &["/bin", "/sbin", "/usr", "/opt", "/System", "/Library", "/Applications", "/nix", "/run"];

pub(super) fn is_assignment(w: &str) -> bool {
    w.split_once('=').is_some_and(|(k, _)| {
        !k.is_empty()
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !k.starts_with(|c: char| c.is_ascii_digit())
    })
}

pub(super) fn join(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

pub(super) fn base_of(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_string()
}

pub(super) fn resolve(token: &str, here: &Path) -> Option<PathBuf> {
    if token.starts_with('~') || token.contains('$') {
        return None;
    }
    let p = Path::new(token);
    Some(if p.is_absolute() { p.to_path_buf() } else { here.join(p) })
}

pub(super) fn is_script_like(name: &str, text: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("");
    matches!(
        ext,
        "sh" | "bash"
            | "zsh"
            | "py"
            | "js"
            | "mjs"
            | "rb"
            | "pl"
            | "php"
            | "lua"
            | "ts"
            | "toml"
            | "json"
            | "mk"
            | "rs"
            | "go"
            | "swift"
            | "command"
    ) || text.starts_with("#!")
        || base_of(name).to_lowercase().contains("makefile")
}

pub(super) fn is_shell_script(name: &str, text: &str) -> bool {
    let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("");
    matches!(ext, "sh" | "bash" | "zsh" | "command")
        || text
            .lines()
            .next()
            .is_some_and(|l| l.starts_with("#!") && (l.contains("sh") && !l.contains("python")))
}
