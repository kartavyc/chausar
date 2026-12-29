//! Whether Claude Code is there, new enough and signed in.

use super::{Claude, ID, NAME, capabilities};
use crate::backend::*;
use crate::fault;
use crate::process::Launch;
use crate::runtime::Runtime;
use async_trait::async_trait;
use chausar_kernel::{Code, Result};
use serde_json::Value;
use std::time::Duration;

const INSTALL: &str = "npm install -g @anthropic-ai/claude-code";
const HELP: &str = "https://code.claude.com/docs/en/setup";
/// The first version that has every option used here.
const OLDEST: [u64; 3] = [2, 1, 265];

/// Which file a program is, so an update is noticed without starting it.
pub(super) type Installed = (std::path::PathBuf, Option<std::time::SystemTime>, u64);
fn installed(program: &Launch) -> Option<Installed> {
    let file = std::fs::canonicalize(&program.program).ok()?;
    let m = std::fs::metadata(&file).ok()?;
    Some((file, m.modified().ok(), m.len()))
}
fn outdated(version: String) -> Health {
    let mut h = Health::new(Found::Broken);
    h.version = Some(version);
    h.capabilities = Some(capabilities());
    let fix = Fix::new(FixKind::Install, "Update Claude Code").command("claude update").url(HELP);
    h.because("This version of Claude Code is too old for Chausar.", fix)
}
fn old(version: &str) -> bool {
    let mut parts = version.split('.');
    let parsed = [(); 3].map(|_| parts.next().and_then(|n| n.parse::<u64>().ok()));
    let [Some(major), Some(minor), Some(patch)] = parsed else { return true };
    parts.next().is_some() || [major, minor, patch] < OLDEST
}
impl Claude {
    fn presence(&self) -> Health {
        let Ok(program) = self.program() else { return not_installed() };
        let judged = self.old.lock().unwrap_or_else(|p| p.into_inner()).clone();
        match judged {
            Some((then, version)) if installed(&program).as_ref() == Some(&then) => outdated(version),
            _ => Health::new(Found::Unproven).because(
                "Claude Code is on this computer.",
                Fix::new(FixKind::CheckAgain, "Check Claude Code"),
            ),
        }
    }
    /// Asked once for each installed program, and again after an update.
    pub(super) async fn too_old(&self, program: &Launch) -> Result<bool> {
        let made = installed(program);
        let known = self.age.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if let (Some(made), Some((then, old))) = (&made, known)
            && *made == then
        {
            return Ok(old);
        }
        let mut ask = program.clone();
        ask.args.push("--version".into());
        let (ok, said) = ask.output(Duration::from_secs(20)).await?;
        let version = said.split_whitespace().next().unwrap_or_default();
        // No version we can read is no proof that it keeps to the rules.
        let old = !ok || old(version);
        *self.age.lock().unwrap_or_else(|p| p.into_inner()) = made.map(|m| (m, old));
        Ok(old)
    }
}

#[async_trait]
impl Backend for Claude {
    async fn glance(&self) -> Health {
        if self.program.is_none() {
            crate::paths::load().await;
        }
        self.presence()
    }
    fn program_presence(&self) -> Option<Health> {
        Some(self.presence())
    }
    async fn check(&self) -> Health {
        let program = match self.launch().await {
            Ok(p) => p,
            Err(e) if e.code == Code::Missing || e.code == Code::NotFound => return not_installed(),
            Err(e) => return Health::broken(&e),
        };
        let ask = |args: &[&str]| {
            let mut l = program.clone();
            l.args.extend(args.iter().map(|a| a.to_string()));
            async move { l.output(Duration::from_secs(20)).await }
        };
        let version = match ask(&["--version"]).await {
            Ok((true, t)) => t.split_whitespace().next().unwrap_or_default().to_string(),
            Ok((false, t)) => {
                return Health::broken(&fault::down(ID, NAME).detail(fault::scrub(&t)));
            }
            Err(e) if e.code == Code::Missing || e.code == Code::NotFound => return not_installed(),
            Err(e) => return Health::broken(&e),
        };
        let too_old = old(&version);
        *self.age.lock().unwrap_or_else(|p| p.into_inner()) = installed(&program).map(|file| (file, too_old));
        *self.old.lock().unwrap_or_else(|p| p.into_inner()) =
            installed(&program).filter(|_| too_old).map(|file| (file, version.clone()));
        if too_old {
            return outdated(version);
        }
        let mut h = Health::new(Found::Unproven);
        h.version = Some(version);
        h.capabilities = Some(capabilities());
        let status: Value = match ask(&["auth", "status"]).await {
            Ok((_, t)) => serde_json::from_str(&t).unwrap_or(Value::Null),
            Err(e) => return Health { version: h.version, ..Health::broken(&e) },
        };
        if status["loggedIn"] != true {
            h.found = Found::NeedsSignIn;
            let fix = Fix::new(FixKind::SignIn, "Sign in to Claude Code");
            let fix = fix.command(self.login());
            return h.because(SIGNED_OUT, fix);
        }
        h.account = Some(match status["authMethod"].as_str() {
            Some("api_key" | "api_key_helper") => "Anthropic API key".to_string(),
            Some("third_party") => "Cloud provider".into(),
            _ => {
                let plan = status["subscriptionType"].as_str().map(|p| format!("Claude {p}"));
                let who = status["email"].as_str().map(str::to_string);
                who.into_iter().chain(plan).collect::<Vec<_>>().join(", ")
            }
        })
        .filter(|a| !a.is_empty());
        h.models = self.models().await.unwrap_or_default();
        // The sign-in is only read from disk here. Nothing has shown that Anthropic accepts it.
        h.because("Signed in, but not tried yet.", Fix::new(FixKind::Test, "Test Claude Code"))
    }
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        self.launch().await?; // makes its folder
        let note = "Run this in a terminal and follow the steps in your browser. Then press Check again.";
        Ok(SignIn::Command { command: self.login(), note: note.into() })
    }
}
impl Claude {
    /// Signing in to Chausar's own folder. Without these it would be the owner's own sign-in.
    fn login(&self) -> String {
        let program = self.program.as_ref().map(|l| l.program.to_string_lossy().into_owned());
        let mut words: Vec<String> =
            self.folders().iter().map(|(k, v)| format!("{k}={}", quoted(v))).collect();
        words.push(quoted(program.as_deref().unwrap_or("claude")));
        words.extend(["auth".into(), "login".into()]);
        words.join(" ")
    }
}
/// One word for a shell, whatever is in it.
fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
/// Chausar has a Claude Code folder of its own, so the owner signs in once more, here.
pub const SIGNED_OUT: &str = "Claude Code is installed but not signed in here. Chausar keeps its own Claude Code sign-in, so its work stays out of your Claude Code. It is the same plan and the same limits.";
fn not_installed() -> Health {
    Health::new(Found::NotInstalled).because(
        "Claude Code is not installed on this computer.",
        Fix::new(FixKind::Install, "Install Claude Code").command(INSTALL).url(HELP),
    )
}
