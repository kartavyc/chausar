//! What a command names and runs, read before anyone is asked and again right before it starts
//! (safety finding 57). A yes to `sh report.sh` is a yes to that script as it is: the question names
//! every file the command line names or starts, shows a script's text, and ties all of it to the yes.
//! What cannot be followed from the command line and the folder is said, never passed over.

use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A file larger than this is not read.
const READ_MAX: u64 = 32 * 1024 * 1024;
const FILES_MAX: usize = 24;
const DEPTH_MAX: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    /// The program that starts.
    Program,
    /// A script, makefile or project file that something else runs.
    Script,
    /// Code written on the command line itself.
    Code,
    /// Any other file the line names.
    File,
}

#[derive(Debug, Clone)]
pub struct Named {
    pub role: Role,
    pub name: String,
    pub bytes: u64,
    pub sha: String,
    pub text: Option<String>,
    /// Where it is on disk, when it was read: held while the command runs.
    pub path: Option<PathBuf>,
}

#[derive(Default)]
pub struct Reading {
    pub files: Vec<Named>,
    pub notes: BTreeSet<String>,
    /// The folder the command runs in, tied to the yes whole (see `held`).
    pub held: Option<super::held::Folder>,
    pub(super) seen: BTreeSet<PathBuf>,
    depth: usize,
    /// Where the command has got to after a `cd` that was followed exactly.
    cwd: Option<PathBuf>,
    /// Set when something on the line changed what the rest of it means and was not followed
    /// exactly: what comes after is not known.
    lost: Option<String>,
}

/// Where a command reads from: its folder, and the folders it may read.
pub struct Ground<'a> {
    pub cwd: &'a Path,
    pub readable: &'a [PathBuf],
}

use super::flags;
use super::known::*;
use super::state;
use super::words::{Cmd, Word, commands};

impl Reading {
    pub fn read(command: &str, g: &Ground) -> Reading {
        let mut r = Reading::default();
        r.scan(command, g);
        r
    }

    pub(super) fn note(&mut self, s: impl Into<String>) {
        self.notes.insert(s.into());
    }

    /// The folder the command is in now, after the `cd`s that were followed.
    pub(super) fn here(&self, g: &Ground) -> PathBuf {
        self.cwd.clone().unwrap_or_else(|| g.cwd.to_path_buf())
    }

    pub(super) fn lose(&mut self, why: impl Into<String>) {
        if self.lost.is_none() {
            self.lost = Some(why.into());
        }
    }

    /// A `cd` is followed only when it is certain to happen, to a folder that is there and may be
    /// read; anything else and the rest of the line is not known.
    fn cd(&mut self, cmd: &Cmd, text: &str, g: &Ground) {
        let args = &cmd.words[1..];
        let word = match args {
            [w] if cmd.words[0].text == "cd" && !w.dynamic && !w.text.starts_with(['-', '~']) => w,
            _ => return self.lose(format!("`{}` to a folder that cannot be followed", join(&cmd.words))),
        };
        let target = self.here(g).join(&word.text);
        let inside =
            |p: &Path| g.readable.iter().any(|r| p.starts_with(r.canonicalize().unwrap_or(r.clone())));
        match target.canonicalize() {
            Ok(t) if t.is_dir() && inside(&t) && state::plain_list(cmd, text) => self.cwd = Some(t),
            _ => self.lose(format!("`cd {}`, which could not be followed exactly", word.text)),
        }
    }

    pub(super) fn scan(&mut self, text: &str, g: &Ground) {
        if self.depth > DEPTH_MAX {
            self.note("it goes further than could be followed");
            return;
        }
        if let Some(why) = state::rewrites_the_line(text) {
            self.lose(why);
        }
        for cmd in commands(text) {
            let Cmd { piped, .. } = cmd;
            let mut words = cmd.words.clone();
            let mut risky: Option<String> = None;
            let mut assigned = false;
            // Settings in front, and programs that only start another one.
            while let Some(w) = words.first() {
                let base = base_of(&w.text);
                if is_assignment(&w.text) {
                    assigned = true;
                    let name = w.text.split('=').next().unwrap_or("");
                    if state::risky_var(name) {
                        risky = Some(format!("{name}= changes what the command means"));
                    }
                    words.remove(0);
                } else if WRAPPERS.contains(&base.as_str()) {
                    words.remove(0);
                    while words.first().is_some_and(|w| {
                        w.text.starts_with('-')
                            || (base == "timeout"
                                && w.text.chars().next().is_some_and(|c| c.is_ascii_digit()))
                            || is_assignment(&w.text) && base == "env"
                    }) {
                        let w = words.remove(0);
                        if base == "env" && is_assignment(&w.text) {
                            let name = w.text.split('=').next().unwrap_or("");
                            if state::risky_var(name) {
                                risky = Some(format!("env {name}= changes what the command means"));
                            }
                        } else if base == "env"
                            && matches!(w.text.as_str(), "-C" | "--chdir" | "-S" | "--split-string" | "-P")
                        {
                            risky = Some(format!("env {} changes what the command means", w.text));
                        }
                    }
                    if base == "sudo" {
                        self.note("it asks to run as an administrator");
                    }
                } else {
                    break;
                }
            }
            // Only settings: they stay for the rest of the line.
            if words.is_empty() {
                if assigned {
                    self.lose("variables set on the line");
                }
                continue;
            }
            let first_base = base_of(&words[0].text);
            if self.lost.is_none() && risky.is_none() {
                if state::KEYWORDS.contains(&first_base.as_str()) {
                    self.lose(format!("`{first_base}`, which runs what is inside it later"));
                } else if first_base == "cd" || first_base == "pushd" {
                    let c = Cmd { words: words.clone(), ..cmd.clone() };
                    if first_base == "cd" {
                        self.cd(&c, text, g);
                    } else {
                        self.lose("`pushd`");
                    }
                    continue;
                } else if state::CHANGES_SHELL.contains(&first_base.as_str()) {
                    // Sourcing a script runs it in this shell: it is shown, and what comes after is not known.
                    if matches!(first_base.as_str(), "source" | ".")
                        && let Some(a) = words.get(1)
                    {
                        self.name(Role::Script, &a.text, g);
                    }
                    self.lose(format!("`{first_base}`"));
                    continue;
                }
            }
            if let Some(why) = self.lost.clone().or(risky) {
                self.note(format!(
                    "what `{}` starts is not known: it comes after {why}",
                    words.iter().map(|w| w.text.as_str()).take(3).collect::<Vec<_>>().join(" ")
                ));
                continue;
            }
            let Some(first) = words.first().cloned() else { continue };
            let args: Vec<Word> = words[1..].to_vec();
            if first.dynamic {
                self.note("which program starts is only decided when it runs");
                continue;
            }
            let base = base_of(&first.text);
            // A folder named by a flag (`make -C tools`): followed exactly, or the files are not known.
            // The programs that start what is written in a file of the folder are read flag by flag:
            // one that is not known to be harmless, even inside a bundle, and which file runs is not known.
            let runner = matches!(
                base.as_str(),
                "make" | "gmake" | "npm" | "pnpm" | "yarn" | "cargo" | "just" | "rake"
            );
            let (dirs, files, args) = match flags::parse(&base, &args).filter(|_| runner) {
                Some(p) => {
                    if let Some(f) = p.unknown {
                        self.note(format!(
                            "what `{base}` starts is not known: `{f}` is not a flag known to be harmless"
                        ));
                        continue;
                    }
                    (p.dirs, p.files, p.rest)
                }
                None => {
                    let (d, a) = state::dir_values(&base, &args);
                    (d, vec![], a)
                }
            };
            let before_cwd = self.cwd.clone();
            if !dirs.is_empty() {
                let simple = matches!(base.as_str(), "make" | "gmake" | "npm" | "pnpm" | "yarn")
                    && dirs.len() == 1
                    && !dirs[0].dynamic
                    // A folder and a file named together: which one is meant is not followed.
                    && files.is_empty();
                let inside = |p: &Path| {
                    g.readable.iter().any(|r| p.starts_with(r.canonicalize().unwrap_or(r.clone())))
                };
                match simple.then(|| self.here(g).join(&dirs[0].text).canonicalize().ok()).flatten() {
                    Some(t) if t.is_dir() && inside(&t) => self.cwd = Some(t),
                    _ => {
                        self.note(format!(
                            "what `{base}` uses is not known: it works in another folder ({})",
                            join(&dirs)
                        ));
                        continue;
                    }
                }
            }
            let mut understood = true;
            if first.text.contains('/') {
                self.name(Role::Program, &first.text, g);
            }
            if piped && SHELLS.contains(&base.as_str()) && args.iter().all(|a| a.text.starts_with('-')) {
                self.note("something is piped into a shell");
            }
            if SHELLS.contains(&base.as_str()) {
                understood = self.shell(&base, &args, g);
            } else if INTERPRETERS.contains(&base.as_str()) || base.starts_with("python") {
                understood = self.interpreter(&base, &args, g);
            } else if matches!(base.as_str(), "make" | "gmake") {
                let here = self.here(g);
                if files.is_empty() {
                    // make reads the first of these that there is, in its own order.
                    // Their exact names, because a disk that ignores case finds "makefile" for "Makefile".
                    let listed: Vec<String> = std::fs::read_dir(&here)
                        .map(|d| d.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
                        .unwrap_or_default();
                    let found = ["GNUmakefile", "makefile", "Makefile"]
                        .into_iter()
                        .find(|f| listed.iter().any(|l| l == f) && here.join(f).is_file());
                    self.name(Role::Script, found.unwrap_or("Makefile"), g);
                } else {
                    for f in &files {
                        self.name(Role::Script, &f.text, g);
                    }
                }
                self.note("make starts the commands written in its makefile");
            } else if matches!(base.as_str(), "npm" | "yarn" | "pnpm") {
                self.package(&base, &args, g);
            } else if base == "cargo" {
                self.name(Role::Script, "Cargo.toml", g);
                if self.here(g).join("build.rs").is_file() {
                    self.name(Role::Script, "build.rs", g);
                }
            } else if matches!(base.as_str(), "just") {
                for f in ["justfile", "Justfile"] {
                    if self.here(g).join(f).is_file() {
                        self.name(Role::Script, f, g);
                    }
                }
            } else if base == "rake" && self.here(g).join("Rakefile").is_file() {
                self.name(Role::Script, "Rakefile", g);
            }
            // Every word understood, or no file the line names is shown as the one that runs.
            if !understood {
                self.cwd = before_cwd;
                continue;
            }
            if RUNS_OTHERS.contains(&base.as_str()) {
                self.note(format!("{base} starts other programs"));
            }
            if matches!(base.as_str(), "find") && args.iter().any(|a| a.text.starts_with("-exec")) {
                self.note("find runs a command on what it finds");
            }
            // Every other file the line names.
            for a in &args {
                if a.dynamic {
                    self.note(
                        "a word has $, backticks or a wildcard, so what it names is only known when it runs",
                    );
                } else if !a.text.starts_with('-') || a.text.contains('=') {
                    let t = a
                        .text
                        .split_once('=')
                        .filter(|_| a.text.starts_with('-'))
                        .map_or(a.text.as_str(), |(_, v)| v);
                    if Path::new(t).extension().is_some() || t.contains('/') || self.here(g).join(t).is_file()
                    {
                        self.name_if_file(t, g);
                    }
                }
            }
            self.cwd = before_cwd;
        }
    }

    /// Reads what another program starts: it begins with the folder this one is in and nothing
    /// changed yet, and what it changes does not reach back.
    pub(super) fn child(&mut self, f: impl FnOnce(&mut Self)) {
        let (cwd, lost) = (self.cwd.clone(), self.lost.take());
        self.depth += 1;
        f(self);
        self.depth -= 1;
        (self.cwd, self.lost) = (cwd, lost);
    }

    /// Code written on the command line.
    pub(super) fn code(&mut self, code: &str) {
        let sha = hex::encode(Sha256::digest(code.as_bytes()));
        self.files.push(Named {
            role: Role::Code,
            name: "code on the command line".into(),
            bytes: code.len() as u64,
            sha,
            text: Some(code.to_string()),
            path: None,
        });
    }

    fn name_if_file(&mut self, token: &str, g: &Ground) {
        if let Some(p) = resolve(token, &self.here(g))
            && p.is_file()
        {
            self.name(Role::File, token, g);
        }
    }

    /// Name one file the line starts or reads, hash it and keep its text when it is a small script.
    pub(super) fn name(&mut self, role: Role, token: &str, g: &Ground) -> Option<Named> {
        let Some(path) = resolve(token, &self.here(g)) else {
            self.note(format!("{token} is somewhere that cannot be followed"));
            return None;
        };
        if !path.exists() {
            if role != Role::File {
                self.note(format!("{token} does not exist now"));
            }
            return None;
        }
        let canon = path.canonicalize().unwrap_or(path.clone());
        if !path.is_file() {
            return None;
        }
        if !self.seen.insert(canon.clone()) || self.files.len() >= FILES_MAX {
            return self.files.iter().find(|f| f.name == token).cloned();
        }
        let inside = g.readable.iter().any(|r| canon.starts_with(r.canonicalize().unwrap_or(r.clone())));
        let system = SYSTEM_DIRS.iter().any(|d| canon.starts_with(d));
        if !inside {
            if system {
                self.files.push(Named {
                    role: Role::Program,
                    name: token.to_string(),
                    bytes: 0,
                    sha: String::new(),
                    text: None,
                    path: None,
                });
            } else {
                self.note(format!(
                    "{token} is outside the folders this command may read, so it was not read"
                ));
            }
            return None;
        }
        let bytes = std::fs::metadata(&canon).map(|m| m.len()).unwrap_or(0);
        if bytes > READ_MAX {
            self.note(format!("{token} is too large to read"));
            return None;
        }
        let Ok(data) = std::fs::read(&canon) else {
            self.note(format!("{token} could not be read"));
            return None;
        };
        let sha = hex::encode(Sha256::digest(&data));
        let text = std::str::from_utf8(&data).ok().filter(|t| !t.contains('\0')).map(str::to_string);
        let shows = role == Role::Script
            || role == Role::Program
            || text.as_ref().is_some_and(|_| is_script_like(token, text.as_deref().unwrap_or("")));
        let n = Named {
            role: if role == Role::File && shows { Role::Script } else { role.clone() },
            name: token.to_string(),
            bytes,
            sha,
            text: if shows { text.clone() } else { None },
            path: Some(canon.clone()),
        };
        self.files.push(n.clone());
        // A shell script that starts others: follow what it names.
        if let (Some(t), true) = (&text, shows)
            && is_shell_script(token, t)
        {
            self.child(|r| {
                for line in t.lines().filter(|l| !l.trim_start().starts_with('#')) {
                    r.scan(line, g);
                }
            });
        }
        let a_script = n.role == Role::Program && text.as_deref().is_some_and(|t| is_script_like(token, t));
        if n.role == Role::Script || n.role == Role::Code || a_script {
            self.note(format!("{token} can start other programs and read other files"));
        }
        Some(n)
    }
}

pub use super::show::{difference, shown};

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
