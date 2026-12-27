//! The environment every program Chausar starts gets: the person's ordinary basics and nothing of
//! Chausar's own (tokens, keys, provider settings). Start programs with `env_clear()` and these.

use std::ffi::OsString;

/// Variables carried over from the engine's environment, when present. None of them holds a
/// secret; anything not listed (API keys, tokens, CHAUSAR_*) never reaches a child.
const KEEP: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TMPDIR",
    "SHELL",
    // Linux desktops: where to draw a window.
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    // Windows basics.
    "SystemRoot",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "COMSPEC",
    "PATHEXT",
    "WINDIR",
];

/// `(name, value)` pairs for a clean child environment, PATH included.
pub fn clean() -> Vec<(String, OsString)> {
    let mut out: Vec<(String, OsString)> =
        KEEP.iter().filter_map(|k| std::env::var_os(k).map(|v| (k.to_string(), v))).collect();
    out.push(("PATH".into(), path()));
    if std::env::var_os("LANG").is_none() {
        out.push(("LANG".into(), "en_US.UTF-8".into()));
    }
    out
}

/// Clear a command's environment down to [`clean`].
pub fn apply(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd.env_clear().envs(clean())
}

/// The engine's PATH plus the usual tool folders a desktop app is often started without.
fn path() -> OsString {
    let mut dirs: Vec<std::path::PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    #[cfg(unix)]
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        let p = std::path::PathBuf::from(extra);
        if !dirs.contains(&p) && p.is_dir() {
            dirs.push(p);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn secrets_do_not_pass() {
        let env = super::clean();
        assert!(env.iter().any(|(k, _)| k == "PATH"));
        assert!(!env.iter().any(|(k, _)| k.contains("TOKEN")
            || k.contains("KEY")
            || k.contains("SECRET")
            || k.starts_with("CHAUSAR")
            || k.starts_with("OPENAI")
            || k.starts_with("ANTHROPIC")));
    }
}
