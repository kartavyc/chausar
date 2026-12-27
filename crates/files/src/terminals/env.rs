//! The environment terminals, processes and git run with: the person's ordinary basics and nothing
//! of Chausar's own (tokens, keys, provider settings).

use std::ffi::OsString;

/// `(name, value)` pairs for a clean child environment: the shared one, plus a terminal type.
pub fn clean() -> Vec<(String, OsString)> {
    let mut out = chausar_confine::env::clean();
    out.push(("TERM".into(), "xterm-256color".into()));
    out.push(("COLORTERM".into(), "truecolor".into()));
    out
}

pub fn clean_command(cmd: &mut std::process::Command) {
    cmd.env_clear();
    for (k, v) in clean() {
        cmd.env(k, v);
    }
}

pub fn clean_pty(cmd: &mut portable_pty::CommandBuilder) {
    cmd.env_clear();
    for (k, v) in clean() {
        cmd.env(k, v);
    }
}

/// The person's shell.
pub fn shell() -> String {
    if cfg!(windows) {
        return std::env::var("COMSPEC").unwrap_or_else(|_| "powershell.exe".into());
    }
    std::env::var("SHELL").ok().filter(|s| std::path::Path::new(s).exists()).unwrap_or_else(|| {
        if std::path::Path::new("/bin/zsh").exists() { "/bin/zsh".into() } else { "/bin/sh".into() }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn secrets_do_not_pass() {
        // SAFETY of the test: only this test touches these names.
        let env = super::clean();
        assert!(env.iter().any(|(k, _)| k == "PATH"));
        assert!(!env.iter().any(|(k, _)| k.contains("TOKEN")
            || k.contains("KEY")
            || k.starts_with("CHAUSAR")
            || k.starts_with("OPENAI")
            || k.starts_with("ANTHROPIC")));
    }
}
