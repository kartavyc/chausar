//! Google's installed CLI. The editor has the same command name, so never
//! guess from PATH. Only the owner runs the official interactive login.
use super::{Acp, Errand, cell};
use crate::backend::SignIn;
use crate::fault;
use crate::private::{Private, only_ours};
use crate::process::Launch;
use chausar_kernel::{Code, Error, Result};
use std::path::Path;
use std::time::Duration;

pub(crate) const ID: &str = "antigravity";
pub(super) const SETUP: &str = "Install Google's Antigravity CLI 1.5.3 or later. Set CHAUSAR_ANTIGRAVITY_PATH to the full path of its executable and restart Chausar.";
pub(super) const REVIEW: &str = "Antigravity CLI uses a separate Google sign-in for Chausar. Starting a new sign-in removes the previous CLI sign-in, its local history, saved AI choices and business permissions for this connection. Connecting opens an empty session with Google to list your plan’s models. The session may stay in your history. No message is sent until you test a model.";
const LOGIN: &str = "Run this once in a terminal on the computer running Chausar. Follow Google’s link and enter the code only in that terminal. After the CLI finishes, press Connect.";
const APP: &str = "--app-data-dir=antigravity-acp";
const ENV: [(&str, &str); 3] = [
    ("WSL_DISTRO_NAME", "Chausar"),
    ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1"),
    ("AGY_CLI_DISABLE_AUTO_UPDATE", "true"),
];

pub(super) fn executable(path: Option<&str>) -> Option<String> {
    let path = path?;
    // A Windows script would be reinterpreted by cmd.exe. Only the native
    // executable can be passed the account directory as an exact argument.
    if cfg!(windows) && !path.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    Path::new(path).is_absolute().then(|| path.to_string())
}

/// True when running on a headless Linux/SSH host where Google's local browser
/// loopback callback cannot be opened directly.
pub fn is_headless_host() -> bool {
    if std::env::var("CHAUSAR_FORCE_HEADLESS").ok().as_deref() == Some("1") {
        return true;
    }
    if cfg!(target_os = "linux") {
        let has_display = std::env::var("DISPLAY").ok().is_some_and(|v| !v.is_empty())
            || std::env::var("WAYLAND_DISPLAY").ok().is_some_and(|v| !v.is_empty());
        return !has_display;
    }
    false
}

/// Refuse browser-loopback sign-in clearly on headless servers.
pub fn ensure_local_callback_available() -> Result<()> {
    if is_headless_host() {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Antigravity CLI sign-in needs a local browser callback and cannot sign in on a headless server.",
        )
        .recovery(
            "Sign in on a desktop computer with a browser, or use another AI provider on this server.",
        ));
    }
    Ok(())
}

pub(super) fn session_meta() -> serde_json::Value {
    serde_json::json!({"antigravity": {"disabledTools": ["schedule", "run_workflow"]}})
}

/// Some CLI failures are delivered as ordinary text followed by end_turn.
/// Never mark an account ready on the strength of one of those notices.
pub(super) fn check_answer(answer: &str, name: &str) -> Result<()> {
    let text = answer.trim_start_matches(['⚠', '\u{fe0f}', ' ', '\n']);
    if text.starts_with("Usage Limit Reached\n")
        || text.starts_with("Individual quota reached")
        || text.starts_with("Third-party quota reached")
    {
        return Err(fault::limited(ID, name, None));
    }
    if text.starts_with("Verification Required")
        || text.starts_with("Verification required.")
        || text.starts_with("Please verify your account in your browser to continue")
        || text.starts_with("Verify your account to continue.")
    {
        return Err(fault::auth(ID, name));
    }
    if text.starts_with("Agent execution error:")
        || text.starts_with("Agent execution terminated due to error")
        || text.starts_with("Agent connection was lost and could not be re-established:")
    {
        return Err(fault::down(ID, name));
    }
    Ok(())
}

fn supported(version: &str) -> bool {
    let mut parts = version.trim().split('.');
    let mut part = || {
        let s = parts.next()?;
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<u32>().ok()
    };
    matches!((part(), part(), part()), (Some(a), Some(b), Some(c)) if (a,b,c) >= (1,5,3))
        && parts.next().is_none()
}

fn text(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or_else(|| Error::invalid("A folder for this program has a name Chausar cannot pass on."))
}

fn scope(l: &mut Launch, home: &Path) -> Result<()> {
    // Neither Gemini API keys, application defaults nor the shared Keychain
    // may select a different account. New and older CLIs use different flags.
    l.only_env = true;
    let home = text(home)?;
    for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "GEMINI_HOME"] {
        l.env.push((key.into(), home.into()));
    }
    l.env.extend(ENV.map(|(k, v)| (k.into(), v.into())));
    #[cfg(windows)]
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP"] {
        if let Ok(value) = std::env::var(key) {
            l.env.push((key.into(), value));
        }
    }
    Ok(())
}

impl Acp {
    pub(super) fn is_antigravity(&self) -> bool {
        self.about.id == ID
    }

    async fn verify_antigravity(&self, program: &Path) -> Result<()> {
        // Older releases can't reliably select an isolated account. Use a
        // throwaway directory even for the version check, never a project.
        let folder = Private::new()?;
        let mut version = Launch::new(program, &["--version"]);
        version.cwd = Some(folder.path().to_owned());
        scope(&mut version, folder.path())?;
        let _cell = if self.shut_in() {
            let (inside, cell) = cell::shut_in(version, folder.path(), &[], Errand::default()).await?;
            version = inside;
            Some(cell)
        } else {
            None
        };
        match version.output(Duration::from_secs(5)).await {
            Ok((true, output)) if supported(&output) => Ok(()),
            _ => Err(self.missing()),
        }
    }

    pub(super) async fn prepare_antigravity(&self, launch: &mut Launch) -> Result<()> {
        self.verify_antigravity(&launch.program).await?;
        let home = self.home();
        if self.place.file_name().is_some_and(|name| name == "unsigned")
            || !home.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            return Err(fault::auth(ID, &self.about.name));
        }
        let home = home.canonicalize()?;
        if home.parent() != Some(self.place.canonicalize()?.as_path()) {
            return Err(fault::auth(ID, &self.about.name));
        }
        scope(launch, &home)?;
        launch.args.extend([format!("--gemini-dir={}", text(&home)?), APP.into()]);
        Ok(())
    }

    pub(super) async fn antigravity_login(&self) -> Result<SignIn> {
        ensure_local_callback_available()?;
        let program = self.program().ok_or_else(|| self.missing())?.program;
        self.verify_antigravity(&program).await?;
        // Each attempt has a new private parent. The command can run once,
        // never over settings or tools left behind by a previous session.
        let place = only_ours(&self.place)?;
        let home = place.join("home");
        let command = login_command(text(&program)?, text(&home)?);
        Ok(SignIn::Command { command, note: LOGIN.into() })
    }
}

#[cfg(not(windows))]
fn login_command(program: &str, home: &str) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let home = quote(home);
    let program = quote(program);
    let env = ENV.map(|(k, v)| format!("{k}={v}")).join(" ");
    format!(
        "(umask 077 && /bin/mkdir {home} && cd {home} && /usr/bin/env -i PATH=/usr/bin:/bin HOME={home} GEMINI_HOME={home} {env} SSH_CONNECTION='127.0.0.1 0 127.0.0.1 0' {program} acp --gemini-dir={home} {APP} --login)"
    )
}

#[cfg(windows)]
fn login_command(program: &str, home: &str) -> String {
    let quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let env = ENV.map(|(k, v)| format!("$env:{k}='{v}'")).join("; ");
    let arg = quote(&format!("--gemini-dir={home}"));
    let home = quote(home);
    let program = quote(program);
    // A child PowerShell keeps the owner's terminal environment unchanged.
    format!(
        "powershell.exe -NoProfile -Command {{ $ErrorActionPreference='Stop'; $h={home}; if (!(Test-Path -LiteralPath (Split-Path -LiteralPath $h))) {{ exit 1 }}; New-Item -ItemType Directory -Path $h | Out-Null; Set-Location -LiteralPath $h; Get-ChildItem Env: | Where-Object {{ $_.Name -notin 'SystemRoot','WINDIR','TEMP','TMP' }} | Remove-Item; $env:HOME=$h; $env:USERPROFILE=$h; $env:APPDATA=$h; $env:LOCALAPPDATA=$h; $env:GEMINI_HOME=$h; {env}; $env:SSH_CONNECTION='127.0.0.1 0 127.0.0.1 0'; & {program} acp {arg} {APP} --login }}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_and_verification_notices_cannot_prove_the_account() {
        let quota = check_answer("⚠ Usage Limit Reached\n\nTry later.", "CLI").unwrap_err();
        assert_eq!(quota.code, chausar_kernel::Code::RateLimited);
        let auth = check_answer("⚠️ Verification Required\n", "CLI").unwrap_err();
        assert_eq!(auth.code, chausar_kernel::Code::AuthRequired);
        assert!(check_answer("ready", "CLI").is_ok());
    }

    #[test]
    fn explicit_path_and_state_folder_support_are_required() {
        assert_eq!(executable(None), None);
        assert_eq!(executable(Some("antigravity")), None);
        assert_eq!(executable(Some("../agy")), None);
        for output in ["1.4.5", "1.5.2", "1.5.3.0", "1.5.3-beta", "editor 2.0.0", "2.0", ""] {
            assert!(!supported(output));
        }
        assert!(supported("1.5.3\n"));
        assert!(supported("1.6.4"));
    }
}
