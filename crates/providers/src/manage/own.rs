//! Providers the owner adds, and what their programs may reach.

use super::Desk;
use super::ops::{Connect, payer, require_access_review};
use super::roster;
use super::service::{self, AccountService};
use super::store::{self, Provider, Reach};
use crate::{backend::Backend, fault, hub::RunUsage, models};
use chausar_kernel::{Code, Ctx, Dispatch, Error, Result, new_id};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

pub(super) const CUSTOM_TEST_LIMIT: Duration = Duration::from_secs(15);

#[derive(Deserialize, JsonSchema)]
pub struct Add {
    /// Create a separate, initially signed-out Codex account. Use providers.sign_in next.
    #[serde(default)]
    pub codex_account: bool,
    /// Another named API key on the service's own address. Mutually exclusive with a server or program.
    #[serde(default)]
    pub service: Option<AccountService>,
    /// Only for a custom server. Defaults to Chat Completions.
    #[serde(default)]
    pub protocol: Option<models::ServerProtocol>,
    /// Model ID for a custom server that does not list its own models.
    #[serde(default)]
    pub manual_model: Option<String>,
    /// Test this advertised model before saving a custom server, keeping its full catalogue.
    #[serde(default)]
    pub test_model: Option<String>,
    /// On the local host, use the tested model if this becomes the only connected AI and no usual AI was chosen.
    #[serde(default)]
    pub use_as_first_default: bool,
    pub name: String,
    /// The server API root, including any version prefix, such as https://example.com/v1.
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    /// Or a program that speaks the Agent Client Protocol: its name or full path.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// The addresses of that program's service, such as api.example.com. It reaches no others.
    #[serde(default)]
    pub hosts: Vec<String>,
    /// As for `providers.connect`.
    #[serde(default)]
    pub agreed: bool,
    /// Exact raw `before_connect` warning the owner reviewed.
    #[serde(default)]
    pub reviewed_access: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Hosts {
    pub id: String,
    /// All of them, such as api.example.com or *.example.com. Replaces the earlier ones.
    pub hosts: Vec<String>,
}
impl Desk {
    pub async fn add(&self, c: &Ctx, i: Add) -> Result<Provider> {
        let name = i.name.trim();
        service::safe_label(
            i.key.as_deref(),
            &[
                name,
                i.base_url.as_deref().unwrap_or_default(),
                i.manual_model.as_deref().unwrap_or_default(),
                i.test_model.as_deref().unwrap_or_default(),
            ],
        )?;
        if name.is_empty()
            || name.chars().count() > 60
            || name.chars().any(char::is_control)
            || fault::scrub(name) != name
        {
            return Err(Error::invalid("Give it a name of up to 60 letters."));
        }
        if i.codex_account {
            if i.service.is_some()
                || i.key.is_some()
                || i.base_url.is_some()
                || i.command.is_some()
                || !i.args.is_empty()
                || !i.hosts.is_empty()
                || i.protocol.is_some()
                || i.manual_model.is_some()
                || i.test_model.is_some()
                || i.use_as_first_default
                || i.agreed
                || i.reviewed_access.is_some()
            {
                return Err(Error::invalid("Enter only a label for a separate Codex sign-in."));
            }
            return self.add_codex(c, name);
        }
        let given =
            |t: &Option<String>| t.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let (base_url, command) = (given(&i.base_url), given(&i.command));
        let test_model = match &i.test_model {
            None => None,
            Some(id)
                if i.service.is_none()
                    && base_url.is_some()
                    && command.is_none()
                    && i.manual_model.is_none() =>
            {
                Some(service::model_id(id)?.ok_or_else(|| Error::invalid("Choose a model to test."))?)
            }
            Some(_) => return Err(Error::invalid("Choose a listed model only for a custom server.")),
        };
        if i.use_as_first_default {
            if !c.is_host_owner() {
                return Err(Error::new(Code::Denied, "Only the owner can choose the usual AI."));
            }
            if test_model.is_none() {
                return Err(Error::invalid("Choose a model to test."));
            }
        }
        let name = i.service.map_or_else(|| name.to_string(), |s| format!("{} · {name}", s.label()));
        let server = i.args.is_empty() && i.hosts.is_empty();
        let reach = match (i.service, &base_url, &command) {
            (Some(s), None, None) if server && i.manual_model.is_none() && i.protocol.is_none() => {
                if i.key.as_deref().is_none_or(|k| k.trim().is_empty()) {
                    return Err(Error::invalid("Enter the key for this account."));
                }
                Reach { service: Some(s), scoped: true, custom: true, ..Reach::default() }
            }
            (None, Some(u), None) if server => {
                let base_url = models::address(u)?;
                service::safe_label(i.key.as_deref(), &[&base_url])?;
                Reach {
                    base_url,
                    protocol: i.protocol,
                    manual_model: service::model_id(i.manual_model.as_deref().unwrap_or_default())?,
                    scoped: true,
                    custom: true,
                    ..Reach::default()
                }
            }
            (None, None, Some(cmd))
                if i.key.is_none() && i.manual_model.is_none() && i.protocol.is_none() =>
            {
                Reach {
                    command: cmd.clone(),
                    args: good_args(&i.args)?,
                    hosts: good_hosts(&i.hosts)?,
                    custom: true,
                    ..Reach::default()
                }
            }
            _ => {
                return Err(Error::invalid(
                    "Give either the address of a server or the command of a program.",
                ));
            }
        };
        let id = new_id("provider");
        let listed = roster::Listed::custom(&id, &name, &reach);
        let backend = listed.build_saved(&c.k, &reach)?;
        let reviewed_access = i.reviewed_access.as_deref().filter(|_| i.agreed);
        require_access_review(&id, &name, backend.before().as_deref(), reviewed_access)?;
        c.write(|tx| {
            if store::list(tx)?.iter().any(|p| p.name.to_lowercase() == name.to_lowercase()) {
                return Err(Error::conflict(
                    "There is already an AI with that name. Choose a different name.",
                )
                .data(json!({"need":"different_name"})));
            }
            store::ensure(tx, &id, &name, listed.kind, &reach)
        })?;
        self.hub.add_backend(&id, &name, &reach.client_id, backend);
        let connect = Connect {
            id: id.clone(),
            key: i.key,
            reviewed_connection: None,
            base_url: None,
            manual_model: None,
            agreed: i.agreed,
            reviewed_access: i.reviewed_access,
        };
        let done = self.connect_with_model(c, connect, test_model, i.use_as_first_default).await;
        if done.is_err() {
            self.forget(c, &id, None).await?; // half added helps nobody
        }
        done
    }

    fn add_codex(&self, c: &Ctx, label: &str) -> Result<Provider> {
        if !matches!(c.actor, chausar_kernel::Actor::Owner) || c.approval().is_some() {
            return Err(Error::new(Code::Denied, "Only the owner can use this."));
        }
        c.workspace()?;
        let id = new_id("codex");
        let name = format!("Codex · {label}");
        let listed = self.codex_account(&id, &name).ok_or_else(|| Error::not_found("provider", "codex"))?;
        let reach = Reach {
            custom: true,
            scoped: true,
            codex_owner: Some(String::new()),
            client_id: new_id("client"),
            ..Default::default()
        };
        let backend = listed.build_saved(&c.k, &reach)?;
        let p = c.write(|tx| {
            if store::list(tx)?.iter().any(|p| p.name.to_lowercase() == name.to_lowercase()) {
                return Err(Error::conflict(
                    "There is already an AI with that name. Choose a different name.",
                )
                .data(json!({"need":"different_name"})));
            }
            store::ensure(tx, &id, &name, listed.kind, &reach)?;
            let health = crate::backend::Health::new(crate::backend::Found::NeedsSignIn).because(
                "Sign in with ChatGPT",
                crate::backend::Fix::new(crate::backend::FixKind::SignIn, "Sign in with ChatGPT"),
            );
            store::apply(tx, &id, &health, super::Look::Glance)
        })?;
        let news = backend.changed();
        self.hub.add_backend(&id, &name, &reach.client_id, backend);
        if let Some(news) = news {
            tokio::spawn(self.clone().follow(c.k.clone(), id, news));
        }
        Ok(p)
    }

    pub(super) async fn probe_selected(
        c: &Ctx,
        workspace: &str,
        id: &str,
        model: String,
        candidate: Arc<dyn Backend>,
        deadline: Instant,
        guard: Option<crate::runtime::PromptGuard>,
    ) -> Result<RunUsage> {
        let mut outcome = None;
        let receipt = c
            .external(
                if id == super::opencode_go::ID { super::opencode_go::OP } else { "providers.add" },
                &new_id("probe"),
                "Test an AI provider",
                if id == super::opencode_go::ID {
                    json!({"provider": id, "model": model})
                } else {
                    json!({"provider": id})
                },
                || async {
                    if deadline <= Instant::now() {
                        return Dispatch::Rejected(fault::answer_timeout());
                    }
                    match Self::probe_guarded(
                        &c.k,
                        workspace,
                        id,
                        Some(model),
                        candidate,
                        Some(deadline),
                        guard,
                    )
                    .await
                    {
                        Ok(proof) => {
                            outcome = Some(Ok(proof));
                            Dispatch::Confirmed(json!({"verified":true}))
                        }
                        Err(e) if fault::why(&e) == Some(fault::reason::EMPTY_ANSWER) => {
                            // A reply arrived, but it did not verify the model.
                            outcome = Some(Err(e));
                            Dispatch::Confirmed(json!({"verified":false}))
                        }
                        Err(e)
                            if matches!(
                                e.code,
                                Code::Timeout | Code::Unavailable | Code::Cancelled | Code::Uncertain
                            ) =>
                        {
                            let message = e.message.clone();
                            outcome = Some(Err(e));
                            Dispatch::Unknown(message)
                        }
                        Err(e) => Dispatch::Rejected(e),
                    }
                },
            )
            .await;
        match (receipt, outcome) {
            (Ok(_), Some(outcome)) => outcome,
            (Err(mut error), Some(Err(cause))) if error.code == Code::Uncertain => {
                error.message = cause.message;
                if cause.code == Code::Timeout
                    && let Some(data) = &mut error.data
                {
                    data["reason"] = json!("timeout");
                }
                Err(error)
            }
            (Err(error), _) => Err(error),
            (Ok(_), None) => Err(Error::internal("model test receipt has no outcome")),
        }
    }
    pub async fn forget(&self, c: &Ctx, id: &str, reviewed: Option<&str>) -> Result<()> {
        c.write(|tx| {
            self.reviewed_connection(tx, id, reviewed, c)?;
            c.k.vault().remove_prefix(tx, &roster::key_name(id))?;
            super::sign_in_expiry::forget(tx, id)?;
            store::clear_review_plan(tx, id)?;
            store::retire_backup(tx, id)?;
            tx.execute("DELETE FROM provider_choices WHERE provider_id=?", [id])?;
            tx.execute("DELETE FROM providers WHERE id=?", [id])?;
            tx.emit(chausar_kernel::NewEvent {
                workspace_id: None,
                topic: "providers".into(),
                kind: "deleted".into(),
                entity_id: id.into(),
                data: serde_json::json!({}),
            })
        })?;
        if let Some(b) = self.hub.remove(id).and_then(|e| e.backend) {
            b.cancel_sign_in().await;
            b.stop().await;
            if let Some(codex) = b.codex() {
                codex.remove_account().await?;
            }
            b.clear().await;
        }
        Ok(())
    }
    /// Let a program reach these too, and try it again with them.
    pub async fn set_hosts(&self, c: &Ctx, i: Hosts) -> Result<Provider> {
        let p = c.read(|db| store::get(db, &i.id))?;
        let listed = self.listed(&p).filter(|l| matches!(l.make, roster::Make::Acp(_))).ok_or_else(|| {
            Error::new(Code::NotAllowedNow, format!("{} needs no addresses.", p.name))
                .recovery("This is only for programs that Chausar shuts in.")
        })?;
        let hosts = good_hosts(&i.hosts)?;
        let mut reach = Reach { hosts, ..p.reach.clone() };
        let changed = reach.hosts != p.hosts;
        if changed {
            reach.replace_client(p.connected);
        }
        let backend = listed.build_saved(&c.k, &reach)?;
        let needs_test = c.write(|tx| {
            let current = store::get(tx, &p.id)?;
            if current.reach != p.reach || current.connected != p.connected {
                return Err(fault::no_access(&p.id));
            }
            store::set_reach(tx, &p.id, &reach)?;
            if changed && current.answered_at.is_some() {
                // An old answer does not prove the new launch. Changing hosts alone
                // does not authorize a new paid test for a working program.
                tx.execute("UPDATE providers SET answered_at=NULL WHERE id=?", [&p.id])?;
                if current.state == store::ProviderState::Ready {
                    store::apply(
                        tx,
                        &p.id,
                        &crate::backend::Health::new(crate::backend::Found::Unproven),
                        super::Look::Glance,
                    )?;
                    return Ok(true);
                }
            }
            Ok(false)
        })?;
        self.install(&c.k, &p, &reach, backend)?;
        if needs_test || p.id == crate::acp::antigravity::ID {
            return c.read(|db| store::get(db, &p.id));
        }
        self.answer(&c.k, &payer(c)?, &p.id).await
    }
}

/// Arguments are kept as they are, and every program on the computer can read them.
fn good_args(all: &[String]) -> Result<Vec<String>> {
    if all.iter().any(|a| fault::scrub(a) != *a) {
        return Err(Error::invalid("One of these arguments looks like a key or a password.").recovery(
            "Leave it out: every program on this computer could read it. Sign in to the program itself instead.",
        ));
    }
    Ok(all.to_vec())
}
fn good_hosts(all: &[String]) -> Result<Vec<String>> {
    let good = |h: &String| {
        let h = h.trim().trim_start_matches("https://").trim_end_matches('/').to_ascii_lowercase();
        let name = h.strip_prefix("*.").unwrap_or(&h);
        let label = |l: &str| {
            !l.is_empty()
                && l.len() < 64
                && !l.starts_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        let named = name.split('.').next_back().is_some_and(|l| l.chars().any(|c| c.is_ascii_alphabetic()));
        (name.len() < 254 && name.contains('.') && name.split('.').all(label) && named)
            .then_some(h.clone())
            .ok_or_else(|| {
                Error::invalid(format!("\"{h}\" is not an address Chausar can allow."))
                    .recovery("Write names only, such as api.example.com or *.example.com.")
            })
    };
    if all.len() > 50 {
        return Err(Error::invalid("That is more than 50 addresses."));
    }
    let mut out = all.iter().filter(|h| !h.trim().is_empty()).map(good).collect::<Result<Vec<_>>>()?;
    out.sort();
    out.dedup();
    Ok(out)
}
