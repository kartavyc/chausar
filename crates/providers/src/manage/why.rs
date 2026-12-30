//! What went wrong with a provider, in plain words, and the one next thing to do about it.

use super::roster;
use super::store::{Provider, ProviderKind, ProviderState};
use crate::backend::{Fix, FixKind};
use crate::fault::{self, reason};
use crate::models::openrouter;
use chausar_kernel::{Code, Error};

pub struct Why {
    pub state: ProviderState,
    pub reason: String,
    pub fix: Fix,
}

/// Problems that a check cannot see are only over when a model answers.
pub fn needs_an_answer(fix: &Option<Fix>) -> bool {
    fix.as_ref().is_some_and(|f| matches!(f.kind, FixKind::Test | FixKind::ChooseModel | FixKind::AllowHosts))
}

/// `None` when the error says nothing about the provider itself.
pub fn explain(p: &Provider, e: &Error) -> Option<Why> {
    let about = |key: &str| e.data.as_ref().and_then(|d| d[key].as_str());
    if e.code == Code::Cancelled || about("provider").is_some_and(|x| x != p.id) {
        return None;
    }
    let name = &p.name;
    let why = |state, reason: String, fix| Some(Why { state, reason, fix });
    let program = p.kind == ProviderKind::Program;
    let answered = p.answered_at.is_some();
    // For one that has answered, a check can tell when the trouble is over. Otherwise only a test can.
    let again = |first: &str| {
        let (kind, verb) = if answered { (FixKind::CheckAgain, "check") } else { (FixKind::Test, "test") };
        Fix::new(
            kind,
            if first.is_empty() {
                format!("{} {name} again", up(verb))
            } else {
                format!("{first}, then {verb} {name} again")
            },
        )
    };
    match e.code {
        Code::AuthRequired if program => {
            if let Some(fix) = crate::acp::Acp::managed_auth_fix(e) {
                return why(ProviderState::NeedsSignIn, e.message.clone(), fix);
            }
            why(
                ProviderState::NeedsSignIn,
                format!("{name} is signed out, or its sign-in has expired."),
                Fix::new(FixKind::SignIn, format!("Sign in to {name}")),
            )
        }
        Code::AuthRequired => {
            let mut fix = Fix::new(FixKind::EnterKey, format!("Enter a new {name} key"));
            fix.url = roster::key_page(&p.id).map(Into::into);
            why(ProviderState::NeedsSignIn, format!("{name} refused the key."), fix)
        }
        Code::Missing if about("need") == Some(p.id.as_str()) => why(
            ProviderState::NotInstalled,
            e.message.clone(),
            Fix::new(FixKind::CheckAgain, format!("Install {name}, then check again")),
        ),
        // This is a ceiling on concurrent requests. A later request can work with the same key.
        Code::BudgetExceeded if openrouter::temporary_spend_error(e) => None,
        Code::BudgetExceeded => why(
            ProviderState::Unhealthy,
            e.message.clone(),
            // Even if it answered before: being signed in does not show that there is credit again.
            Fix::new(
                FixKind::Test,
                if openrouter::account_spend_error(e)
                    || matches!(fault::why(e), Some(reason::PAYMENT_METHOD_REQUIRED | reason::PLAN_DEPLETED))
                {
                    e.recovery.clone().unwrap_or_else(|| format!("Test {name}"))
                } else {
                    format!("Add credit, then test {name} again")
                },
            ),
        ),
        // It works, it is only used up for now.
        Code::RateLimited if answered => {
            why(p.state, e.message.clone(), Fix::new(FixKind::CheckAgain, "Wait for the limit to reset"))
        }
        Code::RateLimited => {
            why(ProviderState::Unhealthy, e.message.clone(), again("Wait for the limit to reset"))
        }
        Code::Unavailable | Code::Timeout => {
            let (text, first) = match fault::why(e) {
                Some(reason::LOST) if program => {
                    (format!("{name} stopped before it finished answering."), "")
                }
                Some(reason::LOST) => {
                    (format!("The connection to {name} closed before the answer was complete."), "")
                }
                _ => (e.message.clone(), fault::first_step(e).unwrap_or_default()),
            };
            why(ProviderState::Unhealthy, text, again(first))
        }
        Code::NotAllowedNow if about("need") == Some("hosts") => {
            let mut fix =
                Fix::new(FixKind::AllowHosts, format!("Allow these addresses if they belong to {name}"));
            let hosts = e.data.as_ref().and_then(|d| serde_json::from_value(d["hosts"].clone()).ok());
            fix.hosts = hosts.unwrap_or_default();
            why(ProviderState::Unhealthy, e.message.clone(), fix)
        }
        // It answered before, so a model, a request or a refusal is not about the provider.
        _ if answered => None,
        Code::NotFound if fault::why(e) == Some(reason::MODEL) => {
            let text = match (about("model"), p.kind) {
                (Some(m), ProviderKind::Local) => format!("{name} does not have the model \"{m}\"."),
                (Some(m), _) => format!("The model \"{m}\" is not available on your {name} account."),
                (None, _) => format!("This model is not available on your {name} account."),
            };
            why(ProviderState::Unhealthy, text, Fix::new(FixKind::ChooseModel, "Choose another model"))
        }
        _ => why(ProviderState::Unhealthy, e.message.clone(), again("")),
    }
}
fn up(verb: &str) -> String {
    let mut c = verb.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
