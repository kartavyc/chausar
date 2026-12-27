//! Finding programs. An app started from the macOS desktop gets a bare PATH without Homebrew, npm
//! or the owner's own folders, so we ask their login shell once and add the usual places.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static SHELL_PATH: OnceLock<Mutex<Option<OsString>>> = OnceLock::new();
const MARK: &str = "__chausar_path__";

/// Ask the login shell for its PATH. Slow the first time (shell start-up files run), then cached
/// until `refresh`.
pub async fn load(refresh: bool) {
    let cell = SHELL_PATH.get_or_init(Mutex::default);
    if !refresh && cell.lock().unwrap_or_else(|p| p.into_inner()).is_some() {
        return;
    }
    let found = shell_path().await;
    let mut slot = cell.lock().unwrap_or_else(|p| p.into_inner());
    if found.is_some() || slot.is_none() {
        *slot = Some(found.unwrap_or_default());
    }
}

#[cfg(unix)]
async fn shell_path() -> Option<OsString> {
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| ["/bin/zsh", "/bin/bash", "/bin/sh"].iter().map(PathBuf::from).find(|p| p.is_file()))?;
    // fish prints lists with spaces; `printenv` gives the real variable in every shell.
    let script = format!("printf %s {MARK}; /usr/bin/printenv PATH; printf %s {MARK}");
    let mut cmd = tokio::process::Command::new(shell);
    cmd.args(["-l", "-i", "-c", &script])
        .env_clear()
        .envs(crate::process::environment())
        .env("PATH", std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".into()))
        .env("TERM", "dumb")
        .env("DISABLE_AUTO_UPDATE", "true")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(8), cmd.output()).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let path = text.split(MARK).nth(1)?.trim();
    (!path.is_empty()).then(|| path.into())
}
#[cfg(not(unix))]
async fn shell_path() -> Option<OsString> {
    None
}

/// Folders where installers put command-line programs, whether or not a shell knows them.
fn usual() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = if cfg!(windows) {
        let var = |v: &str| std::env::var_os(v).map(PathBuf::from);
        [
            var("APPDATA").map(|p| p.join("npm")),
            var("LOCALAPPDATA").map(|p| p.join("Programs")),
            var("LOCALAPPDATA").map(|p| p.join("Microsoft/WinGet/Links")),
            var("ProgramFiles").map(|p| p.join("nodejs")),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/home/linuxbrew/.linuxbrew/bin",
            "/snap/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
        .map(PathBuf::from)
        .to_vec()
    };
    let Some(home) = std::env::home_dir() else { return out };
    out.extend(
        [
            ".local/bin",
            "bin",
            ".bun/bin",
            ".npm-global/bin",
            ".cargo/bin",
            ".volta/bin",
            ".deno/bin",
            ".asdf/shims",
            ".local/share/mise/shims",
            "Library/pnpm",
            ".local/share/pnpm",
            ".claude/local",
            ".opencode/bin",
            ".grok/bin",
            ".kimi/bin",
            ".vibe/bin",
            ".lmstudio/bin",
        ]
        .map(|p| home.join(p)),
    );
    // Node version managers keep one folder per version; newest first.
    for (root, tail) in [
        (".nvm/versions/node", "bin"),
        (".fnm/node-versions", "installation/bin"),
        (".local/share/fnm/node-versions", "installation/bin"),
    ] {
        let mut versions: Vec<PathBuf> =
            std::fs::read_dir(home.join(root)).into_iter().flatten().flatten().map(|e| e.path()).collect();
        versions.sort_by_key(|p| std::cmp::Reverse(numbers(p)));
        out.extend(versions.into_iter().map(|p| p.join(tail)));
    }
    out
}
fn numbers(p: &Path) -> Vec<u64> {
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

/// Everywhere worth looking, best first: the engine's own PATH, the login shell's, usual places.
pub fn search() -> Vec<PathBuf> {
    let shell = SHELL_PATH.get().and_then(|c| c.lock().unwrap_or_else(|p| p.into_inner()).clone());
    let mut seen = BTreeSet::new();
    let own = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&own)
        .chain(shell.iter().flat_map(std::env::split_paths).collect::<Vec<_>>())
        .chain(usual())
        .filter(|p| p.is_absolute() && seen.insert(p.clone()))
        .collect()
}
/// The PATH to give programs we start, so a script can find its own interpreter.
pub fn joined() -> OsString {
    std::env::join_paths(search().into_iter().filter(|p| p.is_dir())).unwrap_or_default()
}

/// The first runnable program called `name` (or an absolute path given as is).
pub fn find(name: &str) -> Option<PathBuf> {
    find_in(name, &search())
}
fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return runnable(direct).then(|| direct.to_path_buf());
    }
    if direct.components().count() != 1 {
        return None;
    }
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    dirs.iter().flat_map(|d| endings.iter().map(move |e| d.join(format!("{name}{e}")))).find(|p| runnable(p))
}
fn runnable(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else { return false };
    #[cfg(unix)]
    let ok = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let ok = true;
    m.is_file() && ok
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn finds_only_runnable_files() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("tool"), "x").unwrap();
        std::fs::write(b.join("tool"), "x").unwrap();
        std::fs::set_permissions(b.join("tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_in("tool", &[a, b.clone()]), Some(b.join("tool")));
        assert_eq!(find_in("../tool", &[b.join("x")]), None);
        assert_eq!(numbers(Path::new("/x/v22.10.1")), vec![22, 10, 1]);
    }

    #[tokio::test]
    async fn the_usual_places_are_searched_without_a_shell() {
        load(false).await;
        let dirs = search();
        assert!(dirs.contains(&PathBuf::from("/usr/local/bin")));
        assert!(dirs.iter().all(|d| d.is_absolute()));
    }
}
