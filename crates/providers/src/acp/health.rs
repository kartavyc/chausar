//! Whether an ACP program is there and signed in. Model discovery needs consent.

use super::{Acp, Errand, QUICK, antigravity};
use crate::backend::*;
use crate::manage::TEST;
use crate::private::{Private, only_ours};
use crate::runtime::{Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use async_trait::async_trait;
use chausar_kernel::{Code, Error, Result, new_id};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

/// Where the owner signs in to a program that gets a home of its own. A new one each time: what an
/// earlier run left behind must not be started by the owner, who has no sandbox around them.
const ENTRANCE: &str = "sign-in";

/// Opt-in metadata from the program's local account status. The program may
/// report it only for a subscription sign-in, never for individual tokens or
/// rate limits. Neither account labels nor free-form values are used here.
fn subscription_expiry(status: &Value) -> Option<SignInExpiry> {
    if status["state"] != "authenticated" {
        return None;
    }
    let metadata = &status["_meta"]["chausar.dev/subscriptionSignIn"];
    Some(SignInExpiry {
        signed_in_at: metadata["signedInAt"].as_i64()?,
        expires_at: metadata["expiresAt"].as_i64()?,
    })
}

fn full_access(name: &str) -> String {
    format!(
        "{name} has tools of its own, and Chausar cannot limit them on this computer. It can open, change and send anything you can, and it may not ask you first."
    )
}

impl Acp {
    fn not_installed(&self) -> Health {
        let mut fix = Fix::new(FixKind::Install, format!("Install {}", self.about.name));
        if let Some(c) = &self.about.install {
            fix = fix.command(c);
        }
        if let Some(u) = &self.about.help {
            fix = fix.url(u);
        }
        if self.is_antigravity() {
            return Health::new(Found::NotInstalled).because(antigravity::SETUP, fix);
        }
        Health::new(Found::NotInstalled)
            .because(format!("{} is not installed on this computer.", self.about.name), fix)
    }
    fn managed_auth(&self, code: Code) -> Option<Error> {
        self.managed_presence()?;
        // The system login command cannot change the managed program's private home.
        Some(
            Error::new(code, "Choose a no-key OpenCode model or connect OpenCode Go separately.")
                .data(json!({"provider":"opencode", "need":"opencode_model"})),
        )
    }
    pub(super) fn auth_required(&self) -> Error {
        self.managed_auth(Code::AuthRequired)
            .unwrap_or_else(|| crate::fault::auth(&self.about.id, &self.about.name))
    }
    pub(crate) fn managed_auth_fix(e: &Error) -> Option<Fix> {
        let data = e.data.as_ref()?;
        (data["provider"] == "opencode" && data["need"] == "opencode_model")
            .then(|| Fix::new(FixKind::CheckAgain, "Check again"))
    }
    fn signed_out(&self, mut h: Health, e: Error) -> Health {
        // Keep the sign-out so the store retires any previous model list and proof.
        h.found = Found::NeedsSignIn;
        h.models.clear();
        if let Some(fix) = Self::managed_auth_fix(&e) {
            return h.because(e.message, fix);
        }
        let fix = Fix::new(FixKind::SignIn, format!("Sign in to {}", self.about.name));
        let fix = match &self.about.sign_in {
            // Shut in, it needs a place made for it first: `providers.sign_in`.
            Some(c) if !self.shut_in() => fix.command(c),
            _ => fix,
        };
        h.because(e.message, fix)
    }
    fn entrances(&self) -> Vec<PathBuf> {
        let all = std::fs::read_dir(&self.place).into_iter().flatten().flatten().map(|e| e.path());
        all.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(ENTRANCE))).collect()
    }
    fn to_test(&self) -> Fix {
        Fix::new(FixKind::Test, format!("Test {}", self.about.name))
    }
    fn managed_presence(&self) -> Option<Health> {
        match self.copies.as_ref()?.selected_version() {
            Ok(Some(version)) => {
                let mut h = Health::new(Found::Unproven);
                h.models = self.known().models;
                h.version = Some(version);
                Some(h)
            }
            Ok(None) => None,
            Err(e) => Some(Health::broken(&crate::codex::managed::opencode::explain(e))),
        }
    }
    fn presence(&self) -> Health {
        if let Some(h) = self.managed_presence() {
            return h;
        }
        match self.program() {
            Some(_) => {
                let mut h = Health::new(Found::Unproven);
                h.models = self.known().models; // what a conversation showed
                h.because(
                    format!("{} is on this computer, but not tried yet.", self.about.name),
                    self.to_test(),
                )
            }
            None => self.not_installed(),
        }
    }
    async fn program_health(&self, catalog: bool) -> Health {
        let folder = if catalog {
            match Private::new() {
                Ok(folder) => Some(folder),
                Err(e) => return Health::broken(&e),
            }
        } else {
            None
        };
        let errand = Errand { cwd: folder.as_ref().map(|d| d.path().to_owned()), ..Errand::default() };
        let mut live = match self.open(errand).await {
            Ok(l) => l,
            Err(e) if e.code == Code::Missing => return self.not_installed(),
            Err(e) if e.code == Code::AuthRequired => {
                return self.signed_out(Health::new(Found::NeedsSignIn), e);
            }
            Err(e) => return Health::broken(&e),
        };
        let mut h = Health::new(Found::Unproven);
        h.version = live.hello["agentInfo"]["version"]
            .as_str()
            .filter(|v| {
                !(self.is_hermes() || self.is_antigravity())
                    || (v.len() <= 48 && v.bytes().all(|b| b.is_ascii_digit() || b".v-+".contains(&b)))
            })
            .map(Into::into);
        h.capabilities = Some(self.able(&live.hello));
        if let Some(folder) = &folder {
            match self.session_models(&mut live, folder).await {
                // Only connect_catalog can publish the list, after rechecking access.
                // A later presence check must never restore an old or rejected list.
                Ok(models) => h.models = models,
                Err(e) => {
                    live.peer.stop_and_wait().await;
                    if e.code == Code::AuthRequired {
                        return self.signed_out(h, e);
                    }
                    return Health::broken(&e);
                }
            }
        }
        self.learn(&live);
        h.capabilities = Some(self.able(&live.hello));
        if !catalog {
            h.models = self.known().models;
        }
        let mut why = format!("{} starts, but has not answered anything yet.", self.about.name);
        if self.is_opencode() && !h.models.is_empty() {
            // An account status cannot describe whether an individual model can be used.
            live.peer.finish(Duration::from_secs(5)).await;
            return h.because(why, Fix::new(FixKind::CheckAgain, "Check again"));
        }
        if !self.is_antigravity()
            && live.hello["agentCapabilities"]["auth"]["status"].is_object()
            && let Ok(v) = Self::call(&mut live, "auth/status", json!({}), QUICK).await
        {
            match v["state"].as_str() {
                Some("unauthenticated") => {
                    let e = self.managed_auth(Code::AuthRequired).unwrap_or_else(|| {
                        Error::new(
                            Code::AuthRequired,
                            format!("{} is installed but not signed in.", self.about.name),
                        )
                    });
                    return self.signed_out(h, e);
                }
                // The protocol says this does not mean the sign-in still works.
                Some("authenticated") => {
                    why = format!("{} is signed in, but not tried yet.", self.about.name);
                    if self.about.sign_in.is_some() {
                        h.sign_in_expiry = subscription_expiry(&v);
                    }
                }
                _ => {}
            }
        }
        live.peer.finish(Duration::from_secs(5)).await;
        if self.is_opencode() || catalog {
            let fix = Fix::new(FixKind::CheckAgain, "Check again");
            if h.models.is_empty() {
                return h.because(format!("{} does not list its models.", self.about.name), fix);
            }
            return h.because(why, fix);
        }
        h.because(why, self.to_test())
    }
}

#[async_trait]
impl Backend for Acp {
    fn opencode(&self) -> Option<&Acp> {
        self.copies.as_ref().map(|_| self)
    }
    async fn glance(&self) -> Health {
        if let Some(h) = self.managed_presence() {
            return h;
        }
        if self.fixed.is_none() && !self.is_antigravity() {
            crate::paths::load().await;
        }
        self.presence()
    }
    fn program_presence(&self) -> Option<Health> {
        Some(self.presence())
    }
    fn restore_catalog(&self, models: Vec<ModelInfo>) {
        // A general OpenCode login is optional for some models. Without the
        // reviewed list the first status poll would revoke even a proven
        // no-key model, or require another session just to list it again.
        if self.is_opencode() {
            self.known.lock().unwrap_or_else(|p| p.into_inner()).models = models;
        }
    }
    async fn check(&self) -> Health {
        // Only an owner-requested empty session can tell if Google accepts the sign-in.
        if self.is_antigravity() {
            return self.presence();
        }
        let health = self.program_health(false).await;
        if self.is_opencode() && matches!(health.found, Found::NeedsSignIn | Found::NotInstalled) {
            self.restore_catalog(Vec::new());
        }
        health
    }
    async fn connection_catalog(&self) -> Health {
        if !self.is_hermes() && !self.is_antigravity() && !self.is_opencode() {
            return self.check().await;
        }
        // Include startup, negotiation, account status and cleanup in one deadline.
        tokio::time::timeout(Duration::from_secs(25), self.program_health(true))
            .await
            .unwrap_or_else(|_| Health::broken(&crate::fault::answer_timeout()))
    }
    async fn answer_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        // A saved connection from an earlier build may still request an automatic test.
        if self.is_antigravity() && req.model.as_deref().is_none_or(|m| m.is_empty() || m == "default") {
            return Err(crate::fault::no_model(&self.about.id, &self.about.name, None));
        }
        if (self.is_opencode() || self.is_hermes()) && req.model.is_none() {
            return Err(crate::fault::no_model(&self.about.id, &self.about.name, None));
        }
        self.turn(req, events).await
    }
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        if self.is_antigravity() {
            return self.antigravity_login().await;
        }
        if let Some(e) = self.managed_auth(Code::NotAllowedNow) {
            return Err(e);
        }
        if self.launch().await.is_none() {
            return Err(self.missing());
        }
        let Some(command) = &self.about.sign_in else {
            let name = &self.about.name;
            return Err(Error::new(
                Code::NotAllowedNow,
                format!("Chausar does not know how to sign in to {name}."),
            )
            .recovery(format!("Sign in with {name} itself, then press Check again.")));
        };
        if !self.shut_in() {
            let note = "Run this in a terminal and follow its steps. Then press Connect.";
            return Ok(SignIn::Command { command: command.clone(), note: note.into() });
        }
        for old in self.entrances() {
            std::fs::remove_dir_all(old)?;
        }
        let home = only_ours(&self.place.join(new_id(ENTRANCE)))?;
        let home = home.to_string_lossy().replace('\'', "'\\''");
        let note = format!(
            "Run this in a terminal and follow its steps. Then press Connect. {} gets a sign-in of its own for Chausar, and the one you have stays as it is.",
            self.about.name
        );
        Ok(SignIn::Command { command: format!("HOME='{home}' {command}"), note })
    }
    async fn signed_in(&self) -> Result<()> {
        if self.is_opencode() {
            return Ok(());
        }
        let used = |p: &PathBuf| std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some());
        let Some(new) = self.entrances().into_iter().find(used) else { return Ok(()) };
        if self.home().exists() {
            std::fs::remove_dir_all(self.home())?;
        }
        Ok(std::fs::rename(new, self.home())?)
    }
    fn caution(&self) -> Option<String> {
        let name = &self.about.name;
        let what = if self.about.elsewhere {
            format!(
                "{name} does the work in a background service of its own, with its own tools, memory and permissions. Chausar cannot limit or see all of what it does there, and it may not ask you first."
            )
        } else if self.shut_in() {
            format!(
                "{name} has tools of its own that Chausar cannot switch off, and it may use them without asking. Chausar keeps it in its work folder, away from your files and sign-ins, and lets it reach only its own service."
            )
        } else {
            full_access(name)
        };
        Some(format!("{what} It does no work for a business until you allow that."))
    }
    fn before(&self) -> Option<String> {
        let name = &self.about.name;
        if self.is_antigravity() {
            return Some(antigravity::REVIEW.into());
        }
        if self.is_hermes() {
            return Some("Connecting starts Hermes with your existing settings and sign-ins. It opens an empty session to list models and may contact your providers. The session may stay in your history. Chausar sends no message until you choose to test a model. Hermes has the same access to files as you do.".into());
        }
        if self.is_opencode() {
            return Some(format!(
                "{} It does no work for a business until you allow that.",
                full_access(name)
            ));
        }
        if self.about.elsewhere {
            return Some(format!(
                "Connecting sends {name} one message: \"{TEST}\" Its own background service answers it, the same one you use outside Chausar. That uses a little of its AI plan, and the conversation stays in its history."
            ));
        }
        if self.registry_digest.is_some() && self.shut_in() {
            return Some(format!(
                "Connecting starts {name} from the ACP registry and sends a test message that may cost money."
            ));
        }
        (!self.shut_in()).then(|| {
            format!(
                "Connecting starts {name} and sends it one message: \"{TEST}\" Chausar cannot limit it on this computer, so it runs with the same access to your files as you have."
            )
        })
    }
    async fn clear(&self) {
        if self.is_opencode() || self.is_hermes() || self.is_antigravity() {
            *self.known.lock().unwrap_or_else(|p| p.into_inner()) = super::Known::default();
            *self.shortening() = Default::default();
        }
        let _ = std::fs::remove_dir_all(&self.place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_subscription_metadata_for_an_authenticated_sign_in_counts() {
        let mut status = json!({"state":"authenticated","expiresAt":700,"resetAt":800});
        assert!(subscription_expiry(&status).is_none());
        status["_meta"] = json!({"chausar.dev/subscriptionSignIn":{"signedInAt":100,"expiresAt":"700"}});
        assert!(subscription_expiry(&status).is_none());
        status["_meta"]["chausar.dev/subscriptionSignIn"]["expiresAt"] = json!(700);
        let stamp = subscription_expiry(&status).unwrap();
        assert!(stamp.is_current(100));
        assert!(!stamp.is_current(99));
        assert!(!stamp.is_current(700));
        status["state"] = json!("unauthenticated");
        assert!(subscription_expiry(&status).is_none());
    }
}
