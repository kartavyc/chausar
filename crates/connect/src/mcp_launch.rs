//! Everything that decides what a server's secret reaches, taken from the launch itself: the
//! transport as stored, field by field, so a field added to it later is part of the place without
//! anyone remembering to add it. Secret values are kept as a keyed hash and never shown; the
//! values of names that make a program load other code are kept and shown. The folders a script
//! loads from beside it are tied by the content of all their files.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::mcp::Transport;
use crate::mcp_place::Place;

/// Environment names that make a program load code from elsewhere, or find other programs.
const LOADERS: &[&str] = &[
    "PATH",
    "PYTHONPATH",
    "PYTHONHOME",
    "PYTHONSTARTUP",
    "PYTHONUSERBASE",
    "NODE_OPTIONS",
    "NODE_PATH",
    "PERL5LIB",
    "PERL5OPT",
    "PERLLIB",
    "RUBYOPT",
    "RUBYLIB",
    "GEM_PATH",
    "GEM_HOME",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "CLASSPATH",
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "NPM_CONFIG_PREFIX",
    "UV_INDEX_URL",
    "PIP_INDEX_URL",
    "NPM_CONFIG_REGISTRY",
];
pub fn loads_code(name: &str) -> bool {
    LOADERS.contains(&name) || name.starts_with("LD_") || name.starts_with("DYLD_")
}

/// How a value of `name` is kept in the place: as it is for a name that loads code (a path, an
/// option), otherwise only a keyed hash, so a saved secret is recognised and never shown.
pub fn recorded(name: &str, value: &str, mark: &dyn Fn(&str) -> String) -> String {
    if loads_code(name) { value.to_string() } else { format!("saved value {}", &mark(value)[..16]) }
}

/// The launch, field by field. `values` holds, by name, what `recorded` made of each environment
/// variable and header.
pub fn launch(t: &Transport, values: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let v = serde_json::to_value(t).unwrap_or(Value::Null);
    flat("", &v, values, &mut out);
    out
}

/// What a script is run by, from its first line: the program itself, or the name `env` looks up.
/// Of everything Chausar's own PATH holds, this is what it decides, so this is kept and not the
/// PATH: that differs between Finder and a terminal, and would ask the owner again for nothing.
pub fn run_by(program: &Path) -> Option<String> {
    if database_file(program) {
        return None;
    }
    use std::io::Read;
    let mut head = vec![];
    std::fs::File::open(program).ok()?.take(512).read_to_end(&mut head).ok()?;
    let line = String::from_utf8_lossy(head.strip_prefix(b"#!")?).lines().next()?.to_string();
    let mut words = line.split_whitespace();
    let first = words.next()?;
    if Path::new(first).file_name()? != "env" {
        return Some(first.to_string());
    }
    words.find(|w| !w.starts_with('-') && !w.contains('=')).map(str::to_string)
}
fn flat(key: &str, v: &Value, values: &BTreeMap<String, String>, out: &mut BTreeMap<String, String>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                let at = if key.is_empty() { k.clone() } else { format!("{key}.{k}") };
                if matches!(key, "env" | "headers") {
                    out.insert(at, values.get(k).cloned().unwrap_or_else(|| text(x)));
                } else {
                    flat(&at, x, values, out);
                }
            }
        }
        x => {
            out.insert(key.to_string(), text(x));
        }
    }
}
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        x => x.to_string(),
    }
}

/// Most files and bytes of a folder whose content is checked; above that it is said to be unchecked.
const MOST_FILES: usize = 5_000;
const MOST_BYTES: u64 = 50 * 1024 * 1024;
pub const UNCHECKED: &str = "too large to check";

pub(crate) fn argument_path(arg: &str, cwd: Option<&Path>) -> PathBuf {
    // A relative file argument is read from the child's working directory.
    cwd.unwrap_or_else(|| Path::new("")).join(arg)
}

/// The folders a program loads code from beside it: the folder of each file its arguments name,
/// and the folder it starts in. Each with a hash of every file in it, or `UNCHECKED`.
pub fn folders(t: &Transport) -> Vec<(String, String)> {
    let Transport::Stdio { args, cwd, .. } = t else { return vec![] };
    let start = cwd.as_deref().map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = args
        .iter()
        .filter_map(|a| {
            let p = argument_path(a, start.as_deref());
            let real = p.canonicalize().ok().filter(|r| r.is_file())?;
            real.parent().map(Path::to_path_buf)
        })
        .collect();
    dirs.extend(start.and_then(|d| d.canonicalize().ok()));
    dirs.sort();
    dirs.dedup();
    dirs.into_iter().map(|d| (d.display().to_string(), folder_hash(&d))).collect()
}
/// Never open a live SQLite file alongside SQLite itself. On Unix, closing even
/// a separate read handle drops this process's locks. Another connection can
/// then truncate mapped shared memory while this process is using it.
pub(crate) fn database_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        matches!(
            n.to_ascii_lowercase().as_str(),
            "chausar.sqlite" | "chausar.sqlite-wal" | "chausar.sqlite-shm" | "chausar.sqlite-journal"
        )
    })
}

fn folder_hash(dir: &Path) -> String {
    let mut files = vec![];
    let mut stack = vec![dir.to_path_buf()];
    let mut bytes = 0u64;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                stack.push(p);
            } else if database_file(&p) && m.is_file() {
                // Runtime data cannot be part of a stable code fingerprint.
                continue;
            } else {
                bytes += m.len();
                files.push(p);
            }
            if files.len() > MOST_FILES || bytes > MOST_BYTES {
                return UNCHECKED.into();
            }
        }
    }
    files.sort();
    let mut h = Sha256::new();
    for f in files {
        h.update(f.strip_prefix(dir).unwrap_or(&f).display().to_string().as_bytes());
        h.update([0]);
        match std::fs::read_link(&f) {
            Ok(to) => h.update(to.display().to_string().as_bytes()),
            Err(_) => h.update(std::fs::read(&f).unwrap_or_default()),
        }
        h.update([0]);
    }
    hex::encode(h.finalize())
}

/// What differs from what was agreed, in words that name what is new. Secret values are named, not shown.
pub fn changes(before: Option<&Place>, now: &Place) -> Vec<String> {
    let empty = BTreeMap::new();
    let (was, is) = (before.map(launch_of).unwrap_or(&empty), launch_of(now));
    let mut out = vec![];
    if before.is_some() && was.is_empty() {
        // Agreed before Chausar kept the whole start: what it was started with is not known.
        out.push("its environment and headers were not recorded before this update".to_string());
    }
    for (k, v) in is.iter().filter(|_| before.is_none() || !was.is_empty()) {
        if was.get(k) != Some(v) {
            out.push(said(k, v, was.contains_key(k)));
        }
    }
    for k in was.keys().filter(|k| !is.contains_key(*k)) {
        out.push(format!("{} is no longer set", name(k)));
    }
    if let (Some(Place::Program { sha256: a, path, .. }), Place::Program { sha256: b, .. }) = (before, now)
        && a != b
    {
        out.push(format!("the program file {} is not the same file", path.as_deref().unwrap_or("?")));
    }
    let files = |p: Option<&Place>| match p {
        Some(Place::Program { files, folders, .. }) => files.iter().chain(folders).cloned().collect(),
        _ => vec![],
    };
    let old: BTreeMap<String, String> = files(before).into_iter().collect();
    for (f, h) in files(Some(now)) {
        if h == UNCHECKED {
            out.push(format!(
                "the code in {f} can change without a question: the folder is too large to check"
            ));
        } else if old.get(&f) != Some(&h) {
            out.push(format!("the code in {f} is new or changed"));
        }
    }
    out
}
fn launch_of(p: &Place) -> &BTreeMap<String, String> {
    match p {
        Place::Program { launch, .. } | Place::Address { launch, .. } => launch,
    }
}
fn name(k: &str) -> String {
    match k.split_once('.') {
        Some(("env", n)) => format!("the environment variable {n}"),
        Some(("headers", n)) => format!("the header {n}"),
        _ => match k {
            "url" => "the address".into(),
            "args" => "the arguments".into(),
            "cwd" => "the folder it starts in".into(),
            "command" => "the program".into(),
            "run by" => "the program that runs it".into(),
            k => k.to_string(),
        },
    }
}
fn said(k: &str, v: &str, was: bool) -> String {
    let n = name(k);
    let now = if was { "is now" } else { "is new" };
    let var = k.split_once('.').map(|x| x.1).unwrap_or("");
    if v.starts_with("saved value ") {
        format!("{n} {now}: a saved value, not shown")
    } else if loads_code(var) {
        format!("{n} {now}: {v}. It makes the program load code from there")
    } else {
        format!("{n} {now}: {v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `root` with the value at `at` replaced.
    fn put(root: &Value, at: &[String], x: Value) -> Value {
        let mut r = root.clone();
        let mut p = &mut r;
        for k in at {
            p = match p {
                Value::Object(o) => o.get_mut(k).unwrap(),
                Value::Array(a) => &mut a[k.parse::<usize>().unwrap()],
                _ => unreachable!(),
            };
        }
        *p = x;
        r
    }
    /// Every leaf of the launch as stored, each changed in turn.
    fn mutations(v: &Value, at: &mut Vec<String>, out: &mut Vec<(String, Value)>, root: &Value) {
        let changed = match v {
            Value::Object(o) => {
                for (k, x) in o {
                    at.push(k.clone());
                    mutations(x, at, out, root);
                    at.pop();
                }
                return;
            }
            Value::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    at.push(i.to_string());
                    mutations(x, at, out, root);
                    at.pop();
                }
                let mut more = a.clone();
                more.push(json!("more"));
                Value::Array(more)
            }
            Value::String(s) => json!(format!("{s}x")),
            Value::Bool(b) => json!(!b),
            Value::Number(n) => json!(n.as_i64().unwrap_or(0) + 1),
            Value::Null => json!("set"),
        };
        out.push((at.join("."), put(root, at, changed)));
    }

    #[test]
    fn a_reserved_database_file_cannot_be_a_tool_or_its_script() {
        for (command, args) in [("chausar.sqlite", vec![]), ("python3", vec!["dir/chausar.sqlite-shm"])] {
            let t: Transport =
                serde_json::from_value(json!({"kind":"stdio","command":command,"args":args,"env":{}}))
                    .unwrap();
            assert!(crate::mcp::check_transport(&t).is_err());
        }
    }

    #[test]
    fn work_in_a_database_does_not_change_a_tool_but_new_code_does() {
        let dir = tempfile::tempdir().unwrap();
        let before = folder_hash(dir.path());
        for suffix in ["", "-shm", "-wal", "-journal"] {
            std::fs::write(dir.path().join(format!("chausar.sqlite{suffix}")), b"runtime data").unwrap();
        }
        assert_eq!(before, folder_hash(dir.path()));
        std::fs::write(dir.path().join("tool.js"), b"new code").unwrap();
        assert_ne!(before, folder_hash(dir.path()));
    }

    /// A field added to the transport later is part of where the secrets go without anyone listing
    /// it: any change to any part of a fully filled launch is another place.
    #[test]
    fn every_part_of_the_launch_is_part_of_the_place() {
        let full = [
            json!({"kind": "stdio", "command": "python3", "args": ["-m", "notes"], "env": {"NOTES_TOKEN": "t", "PYTHONPATH": "/a"}, "cwd": "/srv"}),
            json!({"kind": "http", "url": "https://x.example/mcp?to=a", "headers": {"X-Api-Key": "t", "X-Team": "b"}}),
        ];
        for t in full {
            let parsed: Transport = serde_json::from_value(t.clone()).unwrap();
            // Nothing in the fully filled launch was left out of what was parsed.
            assert_eq!(serde_json::to_value(&parsed).unwrap(), t, "fill every field of Transport here");
            let before = launch(&parsed, &BTreeMap::new());
            let mut out = vec![];
            mutations(&t, &mut vec![], &mut out, &t);
            assert!(out.len() >= 4);
            for (at, changed) in out {
                if at == "kind" {
                    continue;
                }
                let Ok(changed) = serde_json::from_value::<Transport>(changed) else { continue };
                assert_ne!(launch(&changed, &BTreeMap::new()), before, "{at} is not part of the place");
            }
        }
    }

    #[test]
    fn a_script_says_what_runs_it() {
        let d = tempfile::tempdir().unwrap();
        let by = |text: &str| {
            let f = d.path().join("script");
            std::fs::write(&f, text).unwrap();
            run_by(&f)
        };
        assert_eq!(by("#!/usr/bin/env node\nx").as_deref(), Some("node"));
        assert_eq!(by("#!/usr/bin/env -S A=1 python3 -u\n").as_deref(), Some("python3"));
        assert_eq!(by("#! /bin/sh -e\n").as_deref(), Some("/bin/sh"));
        assert_eq!(by("\u{7f}ELF"), None);
        assert_eq!(by(""), None);
    }

    #[test]
    fn a_secret_is_named_and_a_loader_is_shown() {
        let mark = |v: &str| format!("{:0>64}", v.len());
        assert!(recorded("NOTES_TOKEN", "secret-1", &mark).starts_with("saved value "));
        assert!(!recorded("NOTES_TOKEN", "secret-1", &mark).contains("secret-1"));
        assert_eq!(recorded("PYTHONPATH", "/x", &mark), "/x");
        assert!(loads_code("DYLD_INSERT_LIBRARIES") && loads_code("LD_PRELOAD") && !loads_code("MODE"));
    }
}
