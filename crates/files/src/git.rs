//! Git for folders that are repositories: status, diff, log and commit. Uses the `git` program with
//! a clean environment; Chausar never pushes.

use crate::store::Store;
use chausar_kernel::{Code, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GitStatus {
    pub branch: String,
    /// Commits not yet pushed, if the branch tracks one.
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<GitChange>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GitChange {
    /// Relative to the repository.
    pub path: String,
    /// Two letters as git prints them, such as ` M`, `A `, `??`.
    pub code: String,
    pub staged: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GitCommit {
    pub hash: String,
    pub summary: String,
    pub author: String,
    pub at: i64,
}

/// Run git in `dir`. A repository's own settings can name programs to run (hooks, a file monitor,
/// filters), and an agent can write those settings, so hooks and the monitor are off and git runs
/// confined to `within` (the repository or the workspace folder holding it), with no network.
pub(crate) fn git(within: &Path, dir: &Path, args: &[&str]) -> Result<String> {
    let mut full: Vec<std::ffi::OsString> = [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.pager=cat",
        "-c",
        "diff.external=",
    ]
    .iter()
    .map(Into::into)
    .collect();
    full.extend(args.iter().map(Into::into));
    let tmp = std::env::temp_dir().join(format!("chausar-git-{}", uuid::Uuid::new_v4().simple()));
    let mut read = vec![];
    if let Some(h) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        // The person's name and email for commits.
        read.extend([h.join(".gitconfig"), h.join(".config/git")].into_iter().filter(|p| p.exists()));
    }
    std::fs::create_dir_all(&tmp)?;
    let rules = chausar_confine::Rules {
        work: vec![within.to_path_buf()],
        read,
        tmp: tmp.canonicalize()?,
        ..Default::default()
    };
    let mut cmd = match chausar_confine::wrap("git".as_ref(), &full, &rules) {
        Some((p, a)) => {
            let mut c = Command::new(p);
            c.args(a);
            c
        }
        None => {
            // Nothing can confine git here: refuse a repository whose own settings start programs.
            if let Some(why) = runs_programs(dir, within) {
                let _ = std::fs::remove_dir_all(&tmp);
                return Err(Error::new(
                    Code::Denied,
                    format!("This repository's settings start other programs ({why}), and Chausar cannot keep them inside on this computer."),
                )
                .recovery("Remove that setting from the repository, or use git in your own terminal."));
            }
            let mut c = Command::new("git");
            c.args(&full);
            c
        }
    };
    cmd.current_dir(dir);
    crate::terminals::env::clean_command(&mut cmd);
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env("TMPDIR", &tmp);
    let out = cmd.output();
    let _ = std::fs::remove_dir_all(&tmp);
    let out = out.map_err(|e| Error::missing("git", "Git is not installed on this computer.").detail(e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(Error::new(
            Code::InvalidInput,
            format!("Git said: {}", err.lines().next().unwrap_or("it failed")),
        )
        .detail(err));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Settings in a repository that make git start a program. `None` when there are none.
fn runs_programs(dir: &Path, within: &Path) -> Option<String> {
    const KEYS: &[&str] = &[
        "filter",
        "textconv",
        "command",
        "pager",
        "sshcommand",
        "editor",
        "credential",
        "program",
        "include",
        "fsmonitor",
        "hookspath",
        "askpass",
        "external",
        "gitproxy",
        "receivepack",
        "uploadpack",
    ];
    let mut d = Some(dir);
    while let Some(here) = d {
        let git = here.join(".git");
        if git.exists() {
            let config =
                if git.is_dir() { git.join("config") } else { return Some("a linked .git file".into()) };
            let text = std::fs::read_to_string(config).unwrap_or_default().to_lowercase();
            for line in text.lines() {
                let l = line.trim();
                if let Some(k) = KEYS.iter().find(|k| l.starts_with(**k) || l.contains(&format!("[{k}"))) {
                    return Some(format!("{k} in .git/config"));
                }
            }
            if std::fs::read_to_string(here.join(".gitattributes"))
                .is_ok_and(|a| a.contains("filter=") || a.contains("diff="))
            {
                return Some("a filter in .gitattributes".into());
            }
            return None;
        }
        if here == within {
            break;
        }
        d = here.parent();
    }
    None
}

impl Store {
    fn repo(&self, ws: &str, path: &str) -> Result<std::path::PathBuf> {
        let loc = self.locate(ws, path)?;
        if !loc.disk.is_dir() {
            return Err(Error::invalid(format!("{} is not a folder.", loc.rel)));
        }
        let top = git(&loc.base, &loc.disk, &["rev-parse", "--show-toplevel"])
            .map_err(|_| Error::new(Code::NotFound, format!("{} is not a git repository.", loc.rel)))?;
        let top = std::path::PathBuf::from(top.trim()).canonicalize()?;
        // The repository must not reach outside the workspace folder that holds it.
        if !top.starts_with(loc.base.canonicalize()?) {
            return Err(Error::new(Code::Denied, "That repository starts outside this workspace's files."));
        }
        Ok(top)
    }
    pub fn git_status(&self, ws: &str, path: &str) -> Result<GitStatus> {
        let dir = self.repo(ws, path)?;
        let raw = git(&dir, &dir, &["status", "--porcelain=v1", "--branch", "-z"])?;
        let mut st = GitStatus { branch: String::new(), ahead: 0, behind: 0, changes: vec![] };
        let mut parts = raw.split('\0').filter(|s| !s.is_empty());
        while let Some(line) = parts.next() {
            if let Some(b) = line.strip_prefix("## ") {
                st.branch = b.split("...").next().unwrap_or(b).to_string();
                let num = |key: &str| {
                    b.split(key)
                        .nth(1)
                        .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0)
                };
                st.ahead = num("ahead ");
                st.behind = num("behind ");
                continue;
            }
            let (code, p) = line.split_at(2.min(line.len()));
            if code.starts_with('R') || code.starts_with('C') {
                parts.next();
            }
            st.changes.push(GitChange {
                path: p.trim_start().to_string(),
                staged: !code.starts_with(' ') && !code.starts_with('?'),
                code: code.to_string(),
            });
        }
        Ok(st)
    }
    /// `all` is what a commit made now would hold: staged and not, against the last commit.
    pub fn git_diff(
        &self,
        ws: &str,
        path: &str,
        file: Option<&str>,
        staged: bool,
        all: bool,
    ) -> Result<String> {
        let dir = self.repo(ws, path)?;
        let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
        if all {
            // Before the first commit there is no HEAD: the staged changes are all there is.
            args.push(if git(&dir, &dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok() {
                "HEAD"
            } else {
                "--cached"
            });
        } else if staged {
            args.push("--cached");
        }
        args.push("--");
        if let Some(f) = file {
            args.push(f);
        }
        Ok(cut(git(&dir, &dir, &args)?))
    }
    /// What one earlier commit changed, as a diff.
    pub fn git_show(&self, ws: &str, path: &str, hash: &str) -> Result<String> {
        // Only a commit's own name: anything else could be read by git as an option or another place.
        if !(4..=64).contains(&hash.len()) || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::invalid("That is not the name of a saved version."));
        }
        let dir = self.repo(ws, path)?;
        let out = git(
            &dir,
            &dir,
            &["show", "--no-color", "--no-ext-diff", "--no-textconv", "--format=", "--end-of-options", hash],
        )?;
        Ok(cut(out))
    }
    pub fn git_log(&self, ws: &str, path: &str, limit: u32) -> Result<Vec<GitCommit>> {
        let dir = self.repo(ws, path)?;
        let n = format!("-n{}", limit.clamp(1, 200));
        let raw = match git(&dir, &dir, &["log", &n, "--format=%H%x1f%s%x1f%an%x1f%at%x1e"]) {
            Ok(r) => r,
            Err(_) => return Ok(vec![]), // no commits yet
        };
        Ok(raw
            .split('\x1e')
            .filter_map(|rec| {
                let f: Vec<&str> = rec.trim().split('\x1f').collect();
                (f.len() == 4).then(|| GitCommit {
                    hash: f[0].into(),
                    summary: f[1].into(),
                    author: f[2].into(),
                    at: f[3].parse::<i64>().unwrap_or(0) * 1000,
                })
            })
            .collect())
    }
    /// Stage `files` (or every change) and commit with `message`.
    pub fn git_commit(&self, ws: &str, path: &str, message: &str, files: &[String]) -> Result<GitCommit> {
        if message.trim().is_empty() {
            return Err(Error::invalid("Write a short message saying what changed."));
        }
        let dir = self.repo(ws, path)?;
        if files.is_empty() {
            git(&dir, &dir, &["add", "--all"])?;
        } else {
            let mut args = vec!["add", "--"];
            args.extend(files.iter().map(String::as_str));
            git(&dir, &dir, &args)?;
        }
        let named = git(&dir, &dir, &["config", "user.email"]).is_ok();
        let mut args: Vec<&str> = if named {
            vec![]
        } else {
            vec!["-c", "user.name=Chausar", "-c", "user.email=chausar@localhost"]
        };
        args.extend(["commit", "--no-verify", "-m", message.trim()]);
        git(&dir, &dir, &args)?;
        self.git_log(ws, path, 1)?
            .into_iter()
            .next()
            .ok_or_else(|| Error::internal("commit not found after committing"))
    }
}

fn cut(mut out: String) -> String {
    if out.len() > 400_000 {
        out.truncate(out.floor_char_boundary(400_000));
        out.push_str("\n… (diff cut short)");
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_that_start_programs_are_found() {
        let d = std::env::temp_dir().join(format!("chausar-git-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join(".git/config"), "[core]\n\tbare = false\n").unwrap();
        assert_eq!(super::runs_programs(&d, &d), None);
        for bad in [
            "[core]\n\tsshCommand = evil\n",
            "[filter \"x\"]\n\tclean = evil\n",
            "[include]\n\tpath = x\n",
            "[diff \"x\"]\n\ttextconv = evil\n",
        ] {
            std::fs::write(d.join(".git/config"), bad).unwrap();
            assert!(super::runs_programs(&d, &d).is_some(), "{bad}");
        }
        std::fs::write(d.join(".git/config"), "").unwrap();
        std::fs::write(d.join(".gitattributes"), "*.txt filter=x\n").unwrap();
        assert!(super::runs_programs(&d, &d).is_some());
        let _ = std::fs::remove_dir_all(&d);
    }
}
