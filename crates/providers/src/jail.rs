//! What the AI programs we start may reach on this computer.
//!
//! A run works for a business or answers strangers, so whatever it reads may try to steer it. It
//! therefore reads its work folder and the programs it needs, never the rest of the owner's home,
//! and it never reaches Chausar's own address: whoever holds the key in Chausar's home could
//! approve requests as the owner.
//!
//! - Codex and Claude Code put a sandbox around their own commands, and one sandbox cannot run
//!   inside another, so they are told the rules (`codex/reach.rs`, `claude/start.rs`).
//! - ACP programs have none we could rely on, so the whole program runs confined (`acp/cell.rs`).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// Chausar's own homes in this process. Kept here, so no runtime can forget to ask.
static CLOSED: RwLock<Vec<PathBuf>> = RwLock::new(vec![]);

/// Nothing a program does may read this place, whatever folder it was given around it.
pub fn close(place: &Path) {
    let place = place.canonicalize().unwrap_or_else(|_| place.to_path_buf());
    let mut all = CLOSED.write().unwrap_or_else(|p| p.into_inner());
    if !all.contains(&place) {
        all.push(place);
    }
}
pub fn closed() -> Vec<PathBuf> {
    CLOSED.read().unwrap_or_else(|p| p.into_inner()).clone()
}

/// Whether a folder is inside a closed place or holds one, links resolved. Such a folder given as
/// an extra one would open the closed place again, because the most exact path wins.
pub fn reaches_closed(dir: &Path) -> bool {
    let Ok(real) = dir.canonicalize() else { return true };
    closed().iter().any(|c| real.starts_with(c) || c.starts_with(&real))
}

/// The extra folders of a turn that may be opened, real paths. The others are left out and the run
/// is told which, in plain words. Profiles saved before this rule may still name them.
pub(crate) async fn extra_folders(
    req: &mut crate::runtime::TurnRequest,
    events: &tokio::sync::mpsc::Sender<crate::runtime::TurnEvent>,
) {
    let (out, kept): (Vec<PathBuf>, Vec<PathBuf>) =
        std::mem::take(&mut req.extra_dirs).into_iter().partition(|d| reaches_closed(d));
    req.extra_dirs = kept.into_iter().filter_map(|d| d.canonicalize().ok()).collect();
    if !out.is_empty() {
        let names: Vec<String> = out.iter().map(|d| d.display().to_string()).collect();
        tracing::warn!(folders = ?names, "extra folders inside Chausar's own home were left out");
        let text = format!(
            "These extra folders were left out because they are Chausar's own or hold it: {}. Choose other folders in the agent's settings.",
            names.join(", ")
        );
        let _ = events.send(crate::runtime::TurnEvent::Notice { text }).await;
    }
}

/// Where programs and their libraries live, beyond the system's own places. Nothing secret.
pub fn tools() -> Vec<PathBuf> {
    let common = [
        "/opt/local",
        "/Library/Developer",
        "/Library/Frameworks",
        "/Library/Fonts",
        "/Library/Java",
        "/Applications/Xcode.app",
    ];
    // Homebrew keeps the databases and settings of its services beside the programs, so not all of it.
    let brew = ["/opt/homebrew", "/usr/local", "/home/linuxbrew/.linuxbrew"];
    let parts = [
        "bin",
        "sbin",
        "lib",
        "libexec",
        "include",
        "share",
        "opt",
        "Cellar",
        "Caskroom",
        "Frameworks",
        "etc/ca-certificates",
        "etc/openssl@3",
    ];
    let brew = brew.iter().flat_map(|b| parts.iter().map(move |p| Path::new(b).join(p)));
    let mut all: Vec<PathBuf> = common.iter().map(PathBuf::from).chain(brew).filter(|p| p.exists()).collect();
    all.extend(chausar_confine::toolchains());
    all
}
/// What a shell and its tools need to know when `/tmp` is closed to them and this folder is theirs.
/// zsh keeps the text of a `<<EOF` in `/tmp` whatever `TMPDIR` says, and without it the command
/// goes on with an empty one and reports success.
pub fn temporary(own: &Path) -> [(&'static str, String); 2] {
    let own = own.to_string_lossy();
    [("TMPDIR", own.to_string()), ("TMPPREFIX", format!("{own}/zsh"))]
}
/// Where programs are looked for. Apple's `python3`, `git` and `cc` in `/usr/bin` only look up the
/// real ones and keep notes in a folder that is closed here, with two lines of errors each time. So
/// the real ones come first.
pub fn path() -> Vec<PathBuf> {
    let mut all = crate::paths::search();
    if let Some(real) = chausar_confine::developer_bin() {
        let at = all.iter().position(|p| p == Path::new("/usr/bin")).unwrap_or(all.len());
        all.insert(at, real);
    }
    all
}
/// Rust finds its toolchains below the real home, which commands no longer see as theirs.
pub fn rustup_home() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".rustup")).filter(|p| p.is_dir())
}
