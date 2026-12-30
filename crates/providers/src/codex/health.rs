//! Whether Codex is there and signed in, its plan's limits, and signing in.

use super::server::{QUICK, failed};
use super::{Codex, ID, NAME, capabilities, text};
use crate::backend::*;
use crate::fault;
use async_trait::async_trait;
use chausar_kernel::Result;
use serde_json::{Value, json};
use tokio::sync::watch;

/// Chausar has a Codex folder of its own, so the owner signs in once more, here.
pub const SIGNED_OUT: &str = "Codex is installed but not signed in here. Chausar keeps its own Codex sign-in, so its work stays out of your Codex app. It is the same plan and the same limits.";
const INSTALL: &str = "npm install -g @openai/codex";
const HELP: &str = "https://developers.openai.com/codex/cli";

/// The plan by the name OpenAI sells it under (learn.chatgpt.com/docs/pricing): Pro has three prices
/// and one name, and Team became Business.
pub(super) fn plan(raw: &str) -> String {
    let name = match raw {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "prolite" | "pro" | "promax" => "Pro",
        "team" | "business" | "self_serve_business_prolite" | "self_serve_business_usage_based" => "Business",
        "enterprise" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" => "Enterprise",
        "edu" | "edu_plus" | "edu_pro" => "Edu",
        _ => return "ChatGPT".into(),
    };
    format!("ChatGPT {name}")
}

pub fn limits(r: &Value) -> Vec<Limit> {
    let mut out = vec![];
    let buckets = match r["rateLimitsByLimitId"].as_object() {
        Some(o) if !o.is_empty() => o.iter().map(|(id, b)| (id == ID, b)).collect(),
        _ => vec![(true, &r["rateLimits"])],
    };
    for (account, b) in buckets {
        // The Codex bucket covers the account. A model-specific limit is independent.
        // Never retain a balance, or infer availability from a numeric amount.
        let credits_available = if account && b["limitId"].as_str().is_none_or(|id| id == ID) {
            let credits = &b["credits"];
            match (credits["hasCredits"].as_bool(), credits["unlimited"].as_bool()) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            }
        } else {
            None
        };
        for w in [&b["primary"], &b["secondary"]] {
            let Some(used) = w["usedPercent"].as_f64() else { continue };
            let minutes = w["windowDurationMins"].as_u64();
            let span = match minutes {
                Some(10080) => "Weekly".to_string(),
                Some(m) if m % 1440 == 0 => format!("{} days", m / 1440),
                Some(m) if m % 60 == 0 => format!("{} hours", m / 60),
                Some(m) => format!("{m} minutes"),
                None => "Plan".into(),
            };
            out.push(Limit {
                name: b["limitName"]
                    .as_str()
                    .map_or(span.clone(), |n| format!("{n}, {}", span.to_lowercase())),
                used_percent: used,
                credits_available,
                window_minutes: minutes,
                resets_at: w["resetsAt"].as_i64().and_then(|s| s.checked_mul(1000)),
            });
        }
    }
    out
}

impl Codex {
    fn installed() -> Health {
        Health::new(Found::Unproven)
            .because("Codex is on this computer.", Fix::new(FixKind::CheckAgain, "Check Codex"))
    }
    fn managed_presence(&self) -> Option<Health> {
        match self.copies.as_ref()?.selected_version() {
            Ok(Some(version)) => Some(Health { version: Some(version), ..Self::installed() }),
            Err(e) => Some(Health::broken(&e)),
            Ok(None) => None,
        }
    }
    fn system_presence(&self) -> Health {
        if self.program.is_some() || super::system().is_some() { Self::installed() } else { not_installed() }
    }
}

#[async_trait]
impl Backend for Codex {
    fn codex(&self) -> Option<&Codex> {
        Some(self)
    }
    async fn glance(&self) -> Health {
        if let Some(health) = self.managed_presence() {
            return health;
        }
        crate::paths::load().await;
        self.system_presence()
    }
    fn program_presence(&self) -> Option<Health> {
        Some(self.managed_presence().unwrap_or_else(|| self.system_presence()))
    }
    async fn check(&self) -> Health {
        let s = match self.server().await {
            Ok(s) => s,
            Err(e) if e.code == chausar_kernel::Code::Missing => {
                return not_installed();
            }
            Err(e) => return Health::broken(&e),
        };
        let mut h = Health::new(Found::Proven);
        h.version = s.version.clone();
        h.capabilities = Some(capabilities());
        let account = match s.call("account/read", json!({})).await {
            Ok(a) => a,
            Err(e) => return Health { version: h.version, ..Health::broken(&failed(e, &s.peer)) },
        };
        let a = &account["account"];
        if a.is_null() && account["requiresOpenaiAuth"] == true {
            h.found = Found::NeedsSignIn;
            return h.because(SIGNED_OUT, Fix::new(FixKind::SignIn, "Sign in with ChatGPT"));
        }
        if let Err(e) = self.check_login(&account, true) {
            return Health::broken(&e);
        }
        h.models = s.models().await.unwrap_or_default();
        if a["type"] != "chatgpt" {
            h.account = Some(if a["type"] == "apiKey" { "OpenAI API key" } else { "Custom provider" }.into());
            h.found = Found::Unproven;
            return h.because("Set up, but not tried yet.", Fix::new(FixKind::Test, "Test Codex"));
        }
        let plan = plan(a["planType"].as_str().unwrap_or_default());
        h.account = [text(&a["email"]), Some(plan)].into_iter().flatten().reduce(|a, b| format!("{a}, {b}"));
        // Reading the plan's limits goes to OpenAI with this account, so it proves the sign-in.
        match s.call("account/rateLimits/read", json!({})).await {
            Ok(r) => h.limits = limits(&r),
            Err(e) => {
                let e = failed(e, &s.peer);
                if e.code == chausar_kernel::Code::AuthRequired {
                    h.found = Found::NeedsSignIn;
                    return h.because(
                        "Your ChatGPT sign-in has expired.",
                        Fix::new(FixKind::SignIn, "Sign in with ChatGPT"),
                    );
                }
                h.found = Found::Broken;
                return h.because(
                    "Codex is signed in, but OpenAI could not be reached.",
                    Fix::new(FixKind::CheckAgain, "Check your internet connection, then check again"),
                );
            }
        }
        // Bind the plan reading to the same personal login, including the
        // built-in account when it competes with a named login.
        if self.named.is_some() || super::recovery::can_continue(&account) {
            let same = s.call("account/read", json!({"refreshToken":false})).await.is_ok_and(|now| {
                now["account"] == account["account"] && self.check_login(&now, true).is_ok()
            });
            if !same {
                return Health::broken(&crate::fault::no_access(ID));
            }
        }
        h
    }

    fn caution(&self) -> Option<String> {
        self.named.as_ref().map(|_| "Use your own personal ChatGPT sign-in. Allow this workspace only if everyone who can start work here may use this account.".into())
    }

    async fn sign_in(&self, way: SignInWay) -> Result<SignIn> {
        let s = self.server().await?;
        let account = s.call("account/read", json!({})).await.map_err(|e| failed(e, &s.peer))?;
        if !account["account"].is_null() {
            self.check_login(&account, true)?;
        }
        // Starting over would replace the account the owner already uses in Codex.
        if !account["account"].is_null() && s.call("account/rateLimits/read", json!({})).await.is_ok() {
            return Ok(SignIn::Done);
        }
        self.cancel_sign_in().await;
        let kind = if way == SignInWay::Code { "chatgptDeviceCode" } else { "chatgpt" };
        let r = s.peer.call("account/login/start", json!({ "type": kind }), QUICK).await;
        let r = r.map_err(|e| failed(e, &s.peer))?;
        s.expect_login(text(&r["loginId"]));
        match (text(&r["authUrl"]), text(&r["verificationUrl"]), text(&r["userCode"])) {
            (Some(url), ..) => Ok(SignIn::OpenUrl { url }),
            (_, Some(url), Some(code)) => Ok(SignIn::Code { url, code }),
            _ => Err(fault::protocol(ID, NAME, "sign-in without an address")),
        }
    }
    async fn cancel_sign_in(&self) {
        let live = self.live.lock().await.clone();
        if let Some(s) = live
            && let Some(id) = s.expect_login(None)
        {
            let _ = s.call("account/login/cancel", json!({ "loginId": id })).await;
        }
    }
    fn changed(&self) -> Option<watch::Receiver<u64>> {
        Some(self.changed.subscribe())
    }
    async fn stop(&self) {
        if let Some(s) = self.live.lock().await.take() {
            if self.named.is_some() {
                s.peer.stop_and_wait().await;
            } else {
                s.peer.stop();
            }
        }
    }
}
fn not_installed() -> Health {
    Health::new(Found::NotInstalled).because(
        "Codex is not installed on this computer.",
        Fix::new(FixKind::Install, "Install Codex").command(INSTALL).url(HELP),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn plans_have_proper_names() {
        assert_eq!(super::plan("prolite"), "ChatGPT Pro");
        assert_eq!(super::plan("brand_new_tier"), "ChatGPT");
        assert_eq!(super::plan(""), "ChatGPT");
    }
}
