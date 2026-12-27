//! How far a terminal's commands may reach, and when the owner is asked first.
//!
//! The owner's own terminals run as the owner. Every command an agent, a workflow or Chausar itself
//! starts runs confined: it reads the system's programs, language toolchains and its workspace's
//! folders, writes only those folders and a private temporary folder, and has no network, local
//! addresses included. Chausar's home (its keys, vault, other workspaces) is closed even when a
//! linked folder would cover it. Asking for network or another folder makes the call `Send`: the
//! owner is asked and told what it wants and why, and a teammate at a paired device is refused.
//! Where nothing can confine a command, and for typing into a terminal the owner opened (which runs
//! as the owner), the call is `Admin`: a new permission, asked for at every autonomy level,
//! autonomous included.

use super::Confinement;
use crate::store::Store;
use chausar_confine::{Net, Rules, Support};
use chausar_kernel::{Actor, Ctx, Effect, Error, Facts, Kernel, Result};
use std::path::PathBuf;

/// Only the owner runs commands as themselves. Everyone else, a teammate at a paired device
/// included, is confined: an unconfined shell could read the engine's key and act as the owner.
pub fn as_person(a: &Actor) -> bool {
    matches!(a, Actor::Owner)
}

/// What a command asks for beyond its workspace.
#[derive(Debug, Clone, Default)]
pub struct Wants {
    pub network: bool,
    pub folders: Vec<String>,
    pub why: Option<String>,
}
impl Wants {
    pub fn more(&self) -> bool {
        self.network || !self.folders.is_empty()
    }
}

/// The port the engine listens on, from its engine.json, so even an open network cannot reach it.
pub fn engine_port(k: &Kernel) -> Option<u16> {
    let text = std::fs::read_to_string(k.home().root().join("engine.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["addr"].as_str()?.parse::<std::net::SocketAddr>().ok().map(|a| a.port())
}

/// Places below the person's home that hold sign-ins, keys and messages. Closed even when a
/// linked folder covers them; what may be read is otherwise a list of what is allowed.
const SECRETS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".config/gcloud",
    ".config/gh",
    ".config/op",
    ".codex",
    ".claude",
    ".claude.json",
    ".config/anthropic",
    ".hermes",
    ".local/share/opencode",
    ".gemini",
    ".cargo/credentials.toml",
    ".cargo/credentials",
    "Library/Keychains",
    "Library/Cookies",
    "Library/Mail",
    "Library/Messages",
    "Library/Application Support/Google",
    "Library/Application Support/Firefox",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/Arc",
    "Library/Safari",
    "Library/Containers/com.apple.Safari",
    ".mozilla",
    ".config/google-chrome",
    ".config/chromium",
    ".local/share/keyrings",
    // What runs when the person next opens a shell, logs in or uses git: writing these would run
    // an agent's program as the person.
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".profile",
    ".config/fish",
    ".config/autostart",
    ".gitconfig",
    ".config/git",
    ".vimrc",
    ".config/nvim",
    ".tmux.conf",
    ".inputrc",
    ".local/bin",
    ".cargo/bin",
    ".cargo/config.toml",
    "Library/LaunchAgents",
    "Library/Preferences",
    "Library/Application Support/com.apple.backgroundtaskmanagementagent",
];

/// The person's home, and every folder above it, are never handed to a command whole.
fn too_wide(p: &std::path::Path) -> bool {
    let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    p.parent().is_none()
        || std::env::var_os("HOME")
            .map(PathBuf::from)
            .and_then(|h| h.canonicalize().ok())
            .is_some_and(|h| h.starts_with(&p))
}

/// Ports a confined command may listen on and reach: its own, so a web project can run its tests.
fn own_ports(n: usize) -> Vec<u16> {
    let held: Vec<std::net::TcpListener> =
        (0..n).filter_map(|_| std::net::TcpListener::bind("127.0.0.1:0").ok()).collect();
    held.iter().filter_map(|l| l.local_addr().ok()).map(|a| a.port()).collect()
}

pub fn rules(k: &Kernel, s: &Store, ws: &str, wants: &Wants) -> Result<Rules> {
    let roots = s.roots(ws)?;
    let mut work = vec![roots.files];
    // A linked folder that is the home or above it is left out: it would open everything.
    work.extend(roots.linked.into_iter().map(|(_, p)| p).filter(|p| p.is_dir() && !too_wide(p)));
    let mut closed = vec![k.home().root().to_path_buf()];
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
        closed.extend(SECRETS.iter().map(|x| h.join(x)));
    }
    let write: Vec<PathBuf> = wants.folders.iter().map(PathBuf::from).collect();
    Ok(Rules {
        work,
        read: chausar_confine::toolchains(),
        write,
        tmp: PathBuf::new(),
        closed,
        net: if wants.network {
            Net::Open { closed_ports: engine_port(k).into_iter().collect(), local_ports: own_ports(3) }
        } else {
            Net::LocalPorts(own_ports(3))
        },
        listen: chausar_confine::support() == Support::Seatbelt,
    })
}

/// How a command by `actor` will run.
pub fn confinement(actor: &Actor, wants: &Wants) -> Confinement {
    if as_person(actor) || chausar_confine::support() == Support::None {
        Confinement::None
    } else if wants.more() {
        Confinement::Widened
    } else {
        Confinement::Confined
    }
}

/// Facts for starting a command: `Send`, with the reason in plain words, when it reaches further
/// than its workspace.
pub fn facts(actor: &Actor, what: &str, wants: &Wants) -> Facts {
    let mut f = Facts { summary: Some(what.to_string()), ..Default::default() };
    if as_person(actor) {
        return f;
    }
    // Only the owner can say yes to more, and a person at another device is not asked first.
    let teammate = matches!(actor, Actor::Person { .. });
    let why = wants.why.as_deref().map(|w| format!(" It says: \"{}\".", w.trim())).unwrap_or_default();
    if chausar_confine::support() == Support::None {
        // Running as the person is a new permission, which is asked for at every level.
        f.effect = Some(Effect::Admin);
        f.summary = Some(format!(
            "{what}. This computer cannot confine commands, so it could reach anything you can.{why}"
        ));
    } else if wants.more() {
        let mut asks = vec![];
        if wants.network {
            asks.push("the internet and devices on your network".to_string());
        }
        if !wants.folders.is_empty() {
            asks.push(format!("these folders: {}", wants.folders.join(", ")));
        }
        f.effect = Some(if teammate { Effect::Admin } else { Effect::Send });
        f.summary = Some(format!("{what}, with access to {}.{why}", asks.join(" and ")));
    }
    f
}

/// Refuse before anyone is asked: more access needs a reason, and folders must be real places.
pub fn check(wants: &Wants) -> Result<()> {
    if wants.more() && wants.why.as_deref().is_none_or(|w| w.trim().is_empty()) {
        return Err(Error::invalid("Say why the command needs the network or other folders.")
            .recovery("Add `why` in plain words; the owner will read it."));
    }
    for f in &wants.folders {
        let p = PathBuf::from(f);
        if !p.is_absolute() || !p.is_dir() {
            return Err(Error::invalid(format!("{f} is not a folder on this computer.")));
        }
        if too_wide(&p) {
            return Err(Error::invalid(format!(
                "{f} holds your whole home folder; name the folder inside it that is needed."
            ))
            .recovery("Ask for a project folder, not the home folder or the disk."));
        }
    }
    Ok(())
}

/// Typing into a terminal the owner opened, or one that runs unconfined, is `Admin`.
pub fn input_facts(c: &Ctx, t: &super::Terminal, data: &str) -> Facts {
    let mut f = Facts {
        summary: Some(format!("Type into \"{}\": {}", t.title, data.chars().take(120).collect::<String>())),
        ..Default::default()
    };
    if as_person(&c.actor) {
        return f;
    }
    // The owner's terminals run as the owner, so they are never confined; a widened one has what
    // one agent was allowed, and only that agent may use it.
    let other = t.by != c.actor.to_string();
    if t.confinement == Confinement::None || (t.confinement == Confinement::Widened && other) {
        f.effect = Some(Effect::Admin);
        f.summary = Some(format!(
            "Type into \"{}\", a terminal that can reach more than its workspace: {}",
            t.title,
            data.chars().take(200).collect::<String>()
        ));
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_home_and_above_are_too_wide() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        assert!(too_wide(std::path::Path::new("/")));
        assert!(too_wide(&home));
        assert!(too_wide(home.parent().unwrap()));
        assert!(!too_wide(&std::env::temp_dir()));
    }
    #[test]
    fn startup_files_are_closed() {
        for f in [".zshrc", ".gitconfig", "Library/LaunchAgents", ".ssh"] {
            assert!(SECRETS.contains(&f), "{f}");
        }
    }
}
