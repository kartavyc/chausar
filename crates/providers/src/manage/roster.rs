//! Which providers exist, and how to build each one.

use super::{
    opencode_go, prompt_cache,
    store::{ProviderKind, Reach},
};
use crate::acp::{
    Acp,
    catalog::{self, Program},
};
use crate::backend::Backend;
use crate::claude::{self, Claude};
use crate::codex::{self, Codex};
use crate::models::{Api, KeySource, Kind};
use chausar_kernel::{Home, Kernel, Result, Secret};
use std::sync::Arc;

#[derive(Clone)]
pub enum Make {
    Codex(Option<crate::process::Launch>),
    Claude,
    Acp(Program),
    Api(Kind),
    Go(String),
    /// Built elsewhere, for tests.
    Ready(Arc<dyn Backend>),
}
#[derive(Clone)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub make: Make,
}
impl Listed {
    fn new(id: &str, name: &str, kind: ProviderKind, make: Make) -> Self {
        Self { id: id.into(), name: name.into(), kind, make }
    }
    /// One the owner described.
    pub fn custom(id: &str, name: &str, reach: &Reach) -> Self {
        if reach.command.is_empty() {
            let kind = reach.service.map_or(Kind::Compatible, |s| s.kind());
            let billing = if reach.service.is_some() { ProviderKind::Api } else { ProviderKind::Local };
            return Self::new(id, name, billing, Make::Api(kind));
        }
        let program = Program::custom(id, name, &reach.command, &reach.args);
        Self::new(id, name, ProviderKind::Program, Make::Acp(program))
    }
    /// Takes a key or an address.
    pub fn api(&self) -> Option<Kind> {
        match self.make {
            Make::Api(k) => Some(k),
            _ => None,
        }
    }
    pub(super) fn native_api(&self, reach: &Reach) -> Option<Kind> {
        let base = api_base(reach);
        self.api().filter(|k| base.is_empty() || base == k.address())
    }
    pub fn build_saved(&self, k: &Kernel, reach: &Reach) -> Result<Arc<dyn Backend>> {
        self.build_with_cache(k.home(), reach, saved_key(k, self, reach), Some(k))
    }
    /// A check of the same connected account uses that workspace's current cache choice.
    pub fn build_candidate(
        &self,
        k: &Kernel,
        reach: &Reach,
        key: KeySource,
        workspace: Option<&str>,
    ) -> Result<Arc<dyn Backend>> {
        let backend = self.build_with_cache(k.home(), reach, key, workspace.map(|_| k))?;
        Ok(workspace.and_then(|w| backend.in_workspace(w)).unwrap_or(backend))
    }
    fn build_with_cache(
        &self,
        home: &Home,
        reach: &Reach,
        key: KeySource,
        saved: Option<&Kernel>,
    ) -> Result<Arc<dyn Backend>> {
        Ok(match &self.make {
            Make::Codex(program) => {
                let k = saved.ok_or_else(|| crate::fault::no_access(&self.id))?;
                Arc::new(Codex::standard(k, &self.id, program.clone())?)
            }
            Make::Claude => Arc::new(
                Claude::at(None, home.dir("programs")?.join(claude::ID).join("home"))
                    .with_prompt_cache(saved.map(prompt_cache::host_mode)),
            ),
            Make::Acp(p) => {
                let mut p = p.clone();
                p.hosts.extend(reach.hosts.iter().cloned());
                let mut place = home.dir("programs")?.join(&self.id);
                if self.id == crate::acp::antigravity::ID {
                    place.push(
                        reach.antigravity_account.map(hex::encode).unwrap_or_else(|| "unsigned".into()),
                    );
                }
                let mut backend = Acp::new(p, None, place);
                if self.id == "opencode"
                    && cfg!(all(target_os = "macos", any(target_arch = "aarch64", target_arch = "x86_64")))
                {
                    backend.copies =
                        Some(codex::managed::Copies::opencode(home.dir("programs")?.join("opencode-copies")));
                }
                backend.registry_digest = reach.registry.as_ref().map(|r| r.digest.clone());
                Arc::new(backend)
            }
            Make::Go(base) => {
                Arc::new(opencode_go::adapter(base, key, reach, saved.map(|k| k.db().clone()))?)
            }
            Make::Api(kind) => {
                let cache = saved.filter(|_| self.native_api(reach) == Some(Kind::Anthropic));
                Arc::new(
                    Api::new(&self.id, &self.name, *kind, api_base(reach), key)?
                        .with_prompt_cache(
                            cache.map(|k| prompt_cache::workspace_mode(k, &self.id, &reach.client_id)),
                        )
                        .with_server_protocol(reach.protocol)
                        .with_manual_model(reach.manual_model.clone()),
                )
            }
            Make::Ready(b) => b.clone(),
        })
    }
}

fn api_base(reach: &Reach) -> &str {
    if reach.service.is_some() { "" } else { &reach.base_url }
}

pub fn standard() -> Vec<Listed> {
    use ProviderKind::{Api as Key, Local, Program as Tool};
    let mut all = vec![
        Listed::new(codex::ID, codex::NAME, Tool, Make::Codex(None)),
        Listed::new(claude::ID, claude::NAME, Tool, Make::Claude),
        Listed::new("openai", "OpenAI", Key, Make::Api(Kind::OpenAi)),
        Listed::new("anthropic", "Anthropic", Key, Make::Api(Kind::Anthropic)),
        Listed::new("gemini", "Google Gemini", Key, Make::Api(Kind::Gemini)),
        Listed::new("openrouter", "OpenRouter", Key, Make::Api(Kind::OpenRouter)),
        Listed::new("deepseek", "DeepSeek", Key, Make::Api(Kind::DeepSeek)),
        Listed::new("inception", "Inception", Key, Make::Api(Kind::Inception)),
        Listed::new(opencode_go::ID, opencode_go::NAME, Key, Make::Go(opencode_go::BASE.into())),
        Listed::new("ollama", "Ollama", Local, Make::Api(Kind::Ollama)),
        Listed::new("lmstudio", "LM Studio", Local, Make::Api(Kind::LmStudio)),
    ];
    all.extend(
        catalog::known().into_iter().map(|p| Listed::new(&p.id.clone(), &p.name.clone(), Tool, Make::Acp(p))),
    );
    all
}

/// Where the owner makes a key for this one.
pub fn key_page(id: &str) -> Option<&'static str> {
    standard().iter().find(|l| l.id == id)?.api()?.key_page()
}
pub fn key_name(id: &str) -> String {
    format!("provider:{id}:key")
}
pub fn credential_name(id: &str, reach: &Reach) -> String {
    let prefix = key_name(id);
    match &reach.key_id {
        Some(slot) => format!("{prefix}:{slot}"),
        None => prefix,
    }
}
/// An in-flight turn must never pick up a replacement key for another server or workspace.
pub fn saved_key(k: &Kernel, provider: &Listed, reach: &Reach) -> KeySource {
    let slot = credential_name(&provider.id, reach);
    let required = reach.key_id.is_some();
    let (vault, db) = (k.vault().clone(), k.db().clone());
    let (id, name, client) = (provider.id.clone(), provider.name.clone(), reach.client_id.clone());
    Arc::new(move || {
        let value = vault.get(&slot)?;
        // Built-ins share a fixed vault slot with the owner's connector settings.
        // Check after reading so a retired runtime cannot carry a new key away.
        let current = db.read(|c| Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM providers WHERE id=? AND coalesce(json_extract(setup,'$.client_id'),'')=?)",
            [&id, &client], |r| r.get::<_, bool>(0),
        )?))?;
        if !current || (required && value.is_none()) {
            return Err(crate::fault::auth(&id, &name));
        }
        Ok(value)
    })
}
pub fn this_key(key: Option<Secret>) -> KeySource {
    Arc::new(move || Ok(key.clone()))
}
