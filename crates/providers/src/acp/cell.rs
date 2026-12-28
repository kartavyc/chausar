//! An ACP program, shut in for as long as it runs.
//!
//! It reads its work folder, itself and the usual programs, and a home of its own where it keeps
//! its sign-in. Not the owner's home: there it would find other programs' sign-ins, and could
//! change its own settings there to start something the next time the owner uses it. It reaches its
//! service and Chausar's tools through a gate (`gate.rs`), and nothing else.

use crate::gate::{Allowed, Gate, Seen};
use crate::private::{Private, only_ours};
use crate::process::{Launch, environment};
use crate::runtime::{McpAddress, TurnRequest};
use crate::{jail, paths};
use chausar_confine::{Net, Rules, Support};
use chausar_kernel::{Error, Result};
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Only where single ports can be opened, which is how it reaches the gate.
pub fn can() -> bool {
    chausar_confine::support() == Support::Seatbelt
}

/// What goes with the work of one start.
#[derive(Default)]
pub struct Errand {
    pub goal_review: bool,
    pub cwd: Option<PathBuf>,
    pub extra_dirs: Vec<PathBuf>,
    /// Copies of what was attached, which it opens itself.
    pub read: Vec<PathBuf>,
    pub web: bool,
    pub tools: Option<McpAddress>,
    pub seen: Seen,
    /// Starts the bridge to Chausar's tools, from inside.
    pub bridge: Option<PathBuf>,
}
impl Errand {
    pub fn of(req: &TurnRequest) -> Self {
        Self {
            cwd: Some(req.cwd.clone()),
            extra_dirs: req.extra_dirs.clone(),
            web: req.network,
            tools: req.mcp.clone(),
            ..Self::default()
        }
    }
}
/// Held while the program runs. The gate and the temporary folder go with it.
pub struct Cell {
    pub gate: Gate,
    _tmp: Private,
}

/// The same start, shut in. `home` is the program's own, kept between starts.
pub async fn shut_in(mut l: Launch, home: &Path, hosts: &[String], e: Errand) -> Result<(Launch, Cell)> {
    let home = only_ours(home)?;
    let gate =
        Gate::open(Allowed { hosts: hosts.to_vec(), web: e.web, tools: e.tools, seen: e.seen }).await?;
    let tmp = Private::new()?;
    let work = l.cwd.get_or_insert_with(|| tmp.path().to_path_buf()).clone();

    let mut read = jail::tools();
    read.extend(std::iter::once(&l.program).chain(&e.bridge).flat_map(|p| parts_of(p)));
    let reachable = |d: &PathBuf| {
        SYSTEM.iter().map(Path::new).any(|s| d.starts_with(s)) || read.iter().any(|r| d.starts_with(r))
    };
    let path = jail::path().into_iter().filter(reachable);
    let path = std::env::join_paths(path).unwrap_or_default();
    read.extend(e.read);
    // ACP adapters can discover project instructions before applying the supplied prompt. The
    // editor can also have a draft or interrupted save under the recovery directory.
    let hidden = crate::workspace_rules::NAMES.map(|name| work.join(name));
    let recovery = [work.join(crate::workspace_rules::STAGE)];
    // The review may read the provider's sign-in, but must leave the ordinary chat's state alone.
    let read_only = if e.goal_review { vec![work.clone(), home.clone()] } else { vec![] };
    let rules = Rules {
        work: [vec![work, home.clone()], e.extra_dirs].concat(),
        read,
        write: vec![],
        tmp: tmp.path().to_path_buf(),
        closed: jail::closed(),
        net: Net::LocalPorts(vec![gate.port()]),
        listen: false,
    };
    let args: Vec<OsString> = l.args.iter().map(OsString::from).collect();
    let (program, args) = chausar_confine::wrap_with_hidden_paths(
        l.program.as_os_str(),
        &args,
        &rules,
        &hidden,
        &recovery,
        &read_only,
    )
    .ok_or_else(|| Error::missing("confinement", "This computer cannot shut a program in."))?;
    let text = |s: &OsStr| s.to_str().map(str::to_string);
    let words: Option<Vec<String>> = args.iter().map(|a| text(a)).collect();
    l.program = program.into();
    l.args = words
        .ok_or_else(|| Error::invalid("A folder for this program has a name Chausar cannot pass on."))?;

    // Not where the owner's other programs keep their settings, nor the owner's own proxy.
    let mut env = environment();
    env.retain(|(k, _)| {
        !k.starts_with("XDG_") && !k.ends_with("_HOME") && !k.contains("CONFIG") && !k.contains("DBUS")
    });
    let own = [("HOME", text(home.as_os_str())), ("PATH", text(&path))];
    env.extend(own.into_iter().filter_map(|(k, v)| Some((k.to_string(), v?))));
    env.extend(jail::temporary(tmp.path()).map(|(k, v)| (k.to_string(), v)));
    env.extend(gate.env());
    env.append(&mut l.env); // what was asked for by name comes last and wins
    l.env = env;
    l.only_env = true;
    Ok((l, Cell { gate, _tmp: tmp }))
}

/// Open to every confined program anyway.
const SYSTEM: &[&str] = &["/usr", "/bin", "/sbin"];

/// The folders a program is made of: where it is installed, and what runs it if it is a script.
fn parts_of(program: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut next = Some(program.to_path_buf());
    for _ in 0..4 {
        let Some(p) = next.take() else { break };
        let Ok(real) = p.canonicalize() else { break };
        out.extend([p, real.clone(), around(&real)]);
        next = runner(&real);
    }
    out
}
/// The smallest folder that holds the whole program, never the owner's home or something as broad.
fn around(real: &Path) -> PathBuf {
    let modules = real.ancestors().filter(|a| a.file_name() == Some("node_modules".as_ref())).last();
    let parent = real.parent().unwrap_or(real);
    let wide = match modules {
        Some(m) => m,
        None if parent.file_name() == Some("bin".as_ref()) => parent.parent().unwrap_or(parent),
        None => parent,
    };
    let home = std::env::home_dir().and_then(|h| h.canonicalize().ok());
    let broad = |d: &Path| {
        d.components().count() < 3
            || home.as_ref().is_some_and(|h| h.starts_with(d) || d.parent() == Some(h))
            || jail::closed().iter().any(|c| c.starts_with(d))
    };
    [wide, parent].into_iter().find(|d| !broad(d)).unwrap_or(real).to_path_buf()
}
/// The program named in a script's first line.
fn runner(script: &Path) -> Option<PathBuf> {
    let mut first = [0; 256];
    let n = std::fs::File::open(script).ok()?.read(&mut first).ok()?;
    let line = std::str::from_utf8(&first[..n]).ok().or_else(|| {
        let cut = first[..n].iter().position(|b| *b == b'\n')?;
        std::str::from_utf8(&first[..cut]).ok()
    })?;
    let mut words = line.lines().next()?.strip_prefix("#!")?.split_whitespace();
    let by = words.next()?;
    if Path::new(by).file_name() != Some("env".as_ref()) {
        return Some(by.into());
    }
    paths::find(words.find(|w| !w.starts_with('-') && !w.contains('='))?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_read_with_its_parts_and_nothing_broader() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let put = |p: &str, text: &str| {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        };
        let python = put("uv/python/cp/bin/python3", "\x7fELF");
        let tool = put("uv/tools/vibe/bin/vibe", &format!("#!{}\nimport x", python.display()));
        let script = put("lib/node_modules/@x/cli/dist/index.js", "#!/usr/bin/env -S no-such-thing\n");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::os::unix::fs::symlink(&script, root.join("bin/cli")).unwrap();

        let parts = parts_of(&tool);
        assert!(parts.contains(&root.join("uv/tools/vibe")) && parts.contains(&root.join("uv/python/cp")));
        let parts = parts_of(&root.join("bin/cli"));
        assert!(parts.contains(&root.join("lib/node_modules")) && !parts.contains(&root));

        let home = std::env::home_dir().unwrap().canonicalize().unwrap();
        for p in [home.join("tool"), home.join(".local/bin/tool"), home.join("bin/tool")] {
            let a = around(&p);
            assert!(a != home && a != home.join(".local") && !home.starts_with(&a), "{}", a.display());
        }
    }
}
