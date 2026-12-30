//! Model APIs: OpenAI, OpenRouter, Anthropic, Gemini, Ollama, LM Studio and anything compatible.
//! They only write text, so Chausar's own loop (`run`) gives them tools.

mod anthropic;
mod chat;
pub(crate) mod compatible;
mod gemini;
pub(crate) mod http;
pub(crate) mod openrouter;
mod quota;
mod responses;
mod run;
mod wire;

use crate::backend::*;
use crate::manage::prompt_cache::{CacheMode, WorkspaceMode};
use crate::runtime::*;
use crate::{fault, paths};
use async_trait::async_trait;
use chat::Flavour;
use chausar_kernel::{Code, Error, Ms, Result, Secret};
use http::{Peer, Place, Trouble};
use reqwest::{RequestBuilder, Url};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use wire::Wire;

/// Wire format only. Custom servers keep their own address, catalogue and credential policy.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ServerProtocol {
    #[default]
    ChatCompletions,
    Responses,
    Messages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    OpenAi,
    OpenRouter,
    Anthropic,
    Gemini,
    DeepSeek,
    Inception,
    Ollama,
    LmStudio,
    /// A custom server. Chat Completions is the default.
    Compatible,
}
impl Kind {
    pub fn address(self) -> &'static str {
        match self {
            Kind::OpenAi => "https://api.openai.com/v1",
            Kind::OpenRouter => "https://openrouter.ai/api/v1",
            Kind::Anthropic => "https://api.anthropic.com",
            Kind::Gemini => "https://generativelanguage.googleapis.com",
            Kind::DeepSeek => "https://api.deepseek.com/v1",
            Kind::Inception => "https://api.inceptionlabs.ai/v1",
            Kind::Ollama => "http://127.0.0.1:11434",
            Kind::LmStudio => "http://127.0.0.1:1234",
            Kind::Compatible => "",
        }
    }
    /// Where the owner makes a key. `None` when it works without one.
    pub fn key_page(self) -> Option<&'static str> {
        match self {
            Kind::OpenAi => Some("https://platform.openai.com/api-keys"),
            Kind::OpenRouter => Some("https://openrouter.ai/keys"),
            Kind::Anthropic => Some("https://platform.claude.com/settings/keys"),
            Kind::Gemini => Some("https://aistudio.google.com/app/apikey"),
            Kind::DeepSeek => Some("https://platform.deepseek.com/api_keys"),
            Kind::Inception => Some("https://platform.inceptionlabs.ai/api-keys"),
            _ => None,
        }
    }
    fn wire(self) -> Box<dyn Wire> {
        match self {
            Kind::OpenAi => Box::new(responses::Responses),
            Kind::Anthropic => Box::new(anthropic::Anthropic::Native),
            Kind::Gemini => Box::new(gemini::Gemini),
            Kind::OpenRouter => Box::new(chat::Chat(Flavour::OpenRouter)),
            Kind::DeepSeek | Kind::Inception => Box::new(chat::Chat(Flavour::Other)),
            Kind::Ollama => Box::new(chat::Chat(Flavour::Ollama)),
            Kind::LmStudio => Box::new(chat::Chat(Flavour::LmStudio)),
            Kind::Compatible => Box::new(chat::Chat(Flavour::Other)),
        }
    }
    /// Suggested when the owner has not chosen: capable, without being the most expensive.
    fn suggested(self) -> &'static [&'static str] {
        match self {
            Kind::OpenAi => &["gpt-6.2-sol", "gpt-6.1-sol", "gpt-6-sol", "gpt-5.6-terra"],
            Kind::Anthropic => &["claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-5", "claude-sonnet-5"],
            Kind::Gemini => &["gemini-4-neon", "gemini-4-hydrogen", "gemini-3.8-flash"],
            _ => &[],
        }
    }
}

/// Reads the key when it is needed, so it is never kept around.
pub type KeySource = Arc<dyn Fn() -> Result<Option<Secret>> + Send + Sync>;
type ModelCache = Arc<Mutex<Option<(Instant, Vec<ModelInfo>)>>>;
const FRESH: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct Api {
    id: String,
    name: String,
    kind: Kind,
    base: String,
    /// Talking to the provider itself rather than something compatible with it.
    official: bool,
    key: KeySource,
    go: Option<crate::manage::opencode_go::Access>,
    wire: Arc<dyn Wire>,
    models: ModelCache,
    openrouter: Arc<openrouter::Catalog>,
    manual: Option<String>,
    verify_model: bool,
    quota: quota::Latest,
    cache: Option<WorkspaceMode>,
    workspace: Option<String>,
}

impl Api {
    /// `base` empty means the provider's own address.
    pub fn new(id: &str, name: &str, kind: Kind, base: &str, key: KeySource) -> Result<Self> {
        let base = if base.is_empty() { kind.address() } else { base };
        let base = address(base)?;
        Ok(Self {
            id: id.into(),
            name: name.into(),
            kind,
            official: base == kind.address(),
            base,
            key,
            go: None,
            wire: Arc::from(kind.wire()),
            models: Arc::default(),
            openrouter: Arc::default(),
            manual: None,
            verify_model: false,
            quota: quota::Latest::default(),
            cache: None,
            workspace: None,
        })
    }
    pub(crate) fn with_go(mut self, access: crate::manage::opencode_go::Access) -> Self {
        self.go = Some(access);
        self
    }
    pub(crate) fn with_server_protocol(mut self, protocol: Option<ServerProtocol>) -> Self {
        if self.kind == Kind::Compatible {
            self.wire = match protocol.unwrap_or_default() {
                ServerProtocol::ChatCompletions => return self,
                ServerProtocol::Responses => Arc::new(responses::Responses),
                ServerProtocol::Messages => Arc::new(anthropic::Anthropic::Custom),
            };
        }
        self
    }
    pub(crate) fn verify_model(mut self) -> Self {
        self.verify_model = true;
        self
    }
    pub(crate) fn with_manual_model(mut self, id: Option<String>) -> Self {
        self.manual = id;
        self
    }
    pub(crate) fn with_prompt_cache(mut self, source: Option<WorkspaceMode>) -> Self {
        self.cache = source;
        self
    }
    fn prompt_cache(&self) -> Result<CacheMode> {
        match (&self.cache, &self.workspace) {
            (Some(get), Some(workspace)) => get(workspace),
            _ => Ok(CacheMode::Default),
        }
    }
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn wire(&self) -> &dyn Wire {
        &*self.wire
    }
    fn official(&self) -> bool {
        self.official
    }
    /// Lets a fixture stand in for the provider's own address, with its prices and rules.
    #[doc(hidden)]
    pub fn as_official(mut self) -> Self {
        self.official = true;
        self
    }
    fn local(&self) -> bool {
        Url::parse(&self.base).is_ok_and(|u| is_near(&u))
    }
    /// How long to wait for the next sign of life. Reasoning can be silent for minutes, and a local
    /// model first has to load.
    fn idle(&self) -> Duration {
        Duration::from_secs(if self.local() { 900 } else { 300 })
    }
    fn peer<'a>(&'a self, model: Option<&'a str>) -> Peer<'a> {
        let usually_here = matches!(self.kind, Kind::Ollama | Kind::LmStudio | Kind::Compatible);
        let place = match (self.local(), usually_here) {
            (false, _) => Place::Online,
            (true, true) => Place::Here,
            (true, false) => Place::Moved,
        };
        Peer {
            id: &self.id,
            name: &self.name,
            place,
            model,
            private: self.kind == Kind::Compatible,
            native_openrouter: self.official && self.kind == Kind::OpenRouter,
        }
    }
    fn direct(&self) -> bool {
        self.kind == Kind::Compatible
            && Url::parse(&self.base).is_ok_and(|u| chausar_net::secret::this_computer(&u))
    }
    fn request(&self, r: RequestBuilder) -> Result<RequestBuilder, Trouble> {
        let key = (self.key)().map_err(Trouble::last)?;
        if key.is_none() && (self.go.is_some() || self.official() && self.kind.key_page().is_some()) {
            return Err(Trouble::last(self.no_key()));
        }
        // A model on the owner's network may be reached over plain http, but not with a key.
        if key.is_some() {
            chausar_net::secret::may_carry_text(&self.base).map_err(Trouble::last)?;
        }
        Ok(r.headers(self.wire.headers(key.as_ref())))
    }
    fn post(&self, path: &str) -> Result<RequestBuilder, Trouble> {
        self.request(http::client(self.direct()).post(format!("{}{path}", self.base)))
    }
    fn no_key(&self) -> Error {
        Error::new(Code::AuthRequired, format!("{} needs a key.", self.name))
            .recovery(format!("Open Settings, AI and enter your {} key.", self.name))
            .data(json!({ "provider": self.id }))
    }
    async fn get(&self, path: &str) -> Result<Value> {
        let peer = self.peer(None);
        let r = self
            .request(http::client(self.direct()).get(format!("{}{path}", self.base)))
            .map_err(|t| t.error)?;
        let r = r.timeout(Duration::from_secs(20)).send().await.map_err(|e| http::failed(&e, peer).error)?;
        let r = http::check(r, peer, now()).await.map_err(|t| t.error)?;
        r.json().await.map_err(|e| fault::protocol(&self.id, &self.name, e.without_url()))
    }

    async fn compatible_models(&self) -> Result<Vec<ModelInfo>> {
        // Pin the credential used in this request so the same value can be excluded from its catalogue.
        let key = (self.key)()?;
        if key.is_some() {
            chausar_net::secret::may_carry_text(&self.base)?;
        }
        let peer = self.peer(None);
        let response = http::client(self.direct())
            .get(format!("{}/models", self.base))
            .headers(self.wire.headers(key.as_ref()))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| http::failed(&e, peer).error)?;
        let response = http::check(response, peer, now()).await.map_err(|t| t.error)?;
        compatible::read(response, key.as_ref(), usize::MAX).await.map_err(|error| match error {
            compatible::CatalogueError::Invalid => {
                fault::protocol(&self.id, &self.name, "invalid or oversized model list")
            }
            compatible::CatalogueError::Provider(complaint) => {
                http::sort(None, &complaint, None, peer, now()).error
            }
        })
    }

    async fn list(&self, refresh: bool) -> Result<Vec<ModelInfo>> {
        if let Some(id) = &self.manual {
            // The owner supplied a route, not a capability or a price list. Do not make a
            // discovery request to a gateway that may deliberately withhold its catalogue.
            return Ok(vec![ModelInfo {
                id: id.clone(),
                name: id.clone(),
                description: None,
                context_window: None,
                max_output: None,
                efforts: vec![],
                hosted: None,
                is_default: true,
                capabilities: Capabilities {
                    tools: self.go.is_some(),
                    steer: true,
                    ..Capabilities::default()
                },
            }]);
        }
        if let Some((at, m)) = &*self.models.lock().unwrap_or_else(|p| p.into_inner())
            && !refresh
            && at.elapsed() < FRESH
        {
            return Ok(m.clone());
        }
        let mut out = if self.kind == Kind::Compatible {
            self.compatible_models().await?
        } else {
            self.native_models().await?
        };
        if self.kind == Kind::Compatible && self.wire.path() != "/chat/completions" {
            for model in &mut out {
                model.capabilities.audio = false;
            }
        }
        let pick =
            self.kind.suggested().iter().find(|s| out.iter().any(|m| m.id == **s)).map(|s| s.to_string());
        let pick = pick.or_else(|| out.iter().find(|m| m.is_default).or(out.first()).map(|m| m.id.clone()));
        out.iter_mut().for_each(|m| m.is_default = Some(&m.id) == pick.as_ref());
        *self.models.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), out.clone()));
        Ok(out)
    }

    async fn native_models(&self) -> Result<Vec<ModelInfo>> {
        let (mut out, mut page) = (vec![], None);
        for _ in 0..10 {
            let Some(path) = self.wire.models_path(page.as_ref()) else { break };
            let p = match self.get(&path).await {
                // Older LM Studio only has the plain list.
                Err(e) if self.kind == Kind::LmStudio && e.code != Code::Unavailable => {
                    self.get("/v1/models").await?
                }
                p => p?,
            };
            out.extend(self.wire.models(&p));
            page = Some(p);
        }
        if self.kind == Kind::Ollama {
            self.describe(&mut out).await;
        }
        Ok(out)
    }
    /// Ollama tells what a model can do one model at a time.
    async fn describe(&self, models: &mut [ModelInfo]) {
        let loaded = self.get("/api/ps").await.unwrap_or_default();
        let mut asked = vec![];
        for m in models.iter().take(40) {
            asked.push(self.show(m.id.clone()));
        }
        let shown = futures::future::join_all(asked).await;
        for (m, v) in models.iter_mut().zip(shown) {
            let running =
                loaded["models"].as_array().into_iter().flatten().find(|l| l["model"] == m.id.as_str());
            if let Some(h) = m.hosted.as_mut() {
                h.loaded = running.is_some();
            }
            let Some(v) = v else { continue };
            let has = |what: &str| v["capabilities"].as_array().is_some_and(|a| a.iter().any(|c| c == what));
            m.capabilities.tools = has("tools");
            m.capabilities.images = has("vision");
            m.capabilities.reasoning = has("thinking");
            if has("thinking") {
                m.efforts = vec![Effort::Low, Effort::Medium, Effort::High];
            }
            // What it is loaded with or set to counts; the model's own maximum is only the ceiling.
            let set = v["parameters"].as_str().and_then(|p| {
                p.lines().find_map(|l| l.trim().strip_prefix("num_ctx")?.trim().parse::<u64>().ok())
            });
            let most = v["model_info"].as_object().and_then(|o| {
                o.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, n)| n.as_u64())
            });
            m.context_window = running.and_then(|l| l["context_length"].as_u64()).or(set).or(most);
        }
    }
    async fn show(&self, model: String) -> Option<Value> {
        let r = self.post("/api/show").ok()?.json(&json!({ "model": model }));
        r.timeout(Duration::from_secs(5)).send().await.ok()?.json().await.ok()
    }
    async fn info(&self, model: &str) -> Option<ModelInfo> {
        let mut matches = self.list(false).await.ok()?.into_iter().filter(|m| m.id == model);
        let mut first = matches.next()?;
        first.capabilities.audio &= matches.next().is_none();
        Some(first)
    }
    async fn default_model(&self) -> Result<String> {
        let all = self.list(false).await?;
        all.into_iter().find(|m| m.is_default).map(|m| m.id).ok_or_else(|| {
            Error::missing("model", format!("{} has no model to use.", self.name))
                .recovery("Choose a model in Settings, AI.")
        })
    }

    async fn catalog(&self, refresh: bool) -> Result<Vec<ModelInfo>> {
        let mut models = self.list(refresh).await?;
        self.openrouter_choices(&mut models).await;
        Ok(models)
    }

    /// The program and app of a local server, and where to get it.
    fn program(&self) -> (&'static str, &'static str, &'static str) {
        match self.kind {
            Kind::Ollama => ("ollama", "/Applications/Ollama.app", "https://ollama.com/download"),
            _ => ("lms", "/Applications/LM Studio.app", "https://lmstudio.ai/download"),
        }
    }
    fn installed(&self) -> bool {
        let (program, app, _) = self.program();
        paths::find(program).is_some() || Path::new(app).exists()
    }
    fn not_running(&self) -> Health {
        if self.installed() {
            return Health::new(Found::Broken).because(
                format!("{} is installed but not running.", self.name),
                Fix::new(FixKind::Start, format!("Start {}, then check again", self.name)),
            );
        }
        Health::new(Found::NotInstalled).because(
            format!("{} is not installed on this computer.", self.name),
            Fix::new(FixKind::Install, format!("Install {}", self.name)).url(self.program().2),
        )
    }
    fn enter_key(&self) -> Fix {
        let fix = Fix::new(FixKind::EnterKey, format!("Enter your {} key", self.name));
        match self.kind.key_page() {
            Some(u) => fix.url(u),
            None => fix,
        }
    }
}

#[async_trait]
impl Runtime for Api {
    fn prompt_tool(&self, operation: &str) -> String {
        operation.replace('.', "__")
    }

    fn capabilities(&self) -> Capabilities {
        if self.manual.is_some() {
            return Capabilities { tools: self.go.is_some(), steer: true, ..Capabilities::default() };
        }
        Capabilities {
            tools: true,
            images: true,
            files: true,
            reasoning: true,
            steer: true,
            structured: true,
            ..Capabilities::default()
        }
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.catalog(false).await
    }
    fn review_cost_bound(&self, model: &str, bytes: usize, now: Ms) -> Option<u64> {
        if !self.official || self.kind != Kind::OpenAi || bytes > 256_000 {
            return None;
        }
        crate::prices::maximum(
            crate::prices::Seller::OpenAi,
            model,
            run::review_input_limit(bytes),
            run::REVIEW_OUTPUT.into(),
            now,
        )
    }
    fn review_model_matches(&self, selected: &str, answered: &str) -> bool {
        crate::prices::same_model(selected, answered)
    }
    async fn review_turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        run::review(self, req, events).await
    }
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn_tracked(req, events, &mut None).await
    }
    fn supports_one_request(&self) -> bool {
        true
    }
    async fn turn_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        run::turn(self, req, events, run::Mode::OneRequest, None, &mut Steering::default()).await
    }
    async fn turn_tracked(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        run::turn(self, req, events, run::Mode::Normal, None, Steering::begin(receipts)).await
    }
    async fn turn_with_voice(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
        voice: crate::VoiceAttachment,
    ) -> Result<Ended> {
        run::turn(self, req, events, run::Mode::Normal, Some(voice), Steering::begin(receipts)).await
    }
}

#[async_trait]
impl Backend for Api {
    fn in_workspace(&self, workspace: &str) -> Option<Arc<dyn Backend>> {
        if self.go.is_none() && self.cache.is_none() && !self.reports_quota() {
            return None;
        }
        Some(Arc::new(Self { workspace: Some(workspace.into()), ..self.clone() }))
    }
    fn quota_service(&self) -> Option<Kind> {
        self.reports_quota().then_some(self.kind)
    }
    fn fallback_quota(&self, workspace: &str, model: &str) -> Option<(Kind, u16)> {
        Some((self.kind, self.quota.remaining(workspace, model, now())?))
    }
    async fn temporary_answer(
        &self,
        req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
    ) -> Option<Result<Ended>> {
        Some(self.turn_once(req, events).await)
    }
    async fn answer_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        run::turn(self, req, events, run::Mode::NoRetry, None, &mut Steering::default()).await
    }
    async fn glance(&self) -> Health {
        let check = Fix::new(FixKind::CheckAgain, format!("Check {}", self.name));
        if self.official() && self.kind.key_page().is_none() {
            paths::load().await;
            if !self.installed() {
                return self.not_running();
            }
            return Health::new(Found::Unproven)
                .because(format!("{} is on this computer.", self.name), check);
        }
        match (self.key)() {
            Ok(None) if self.go.is_some() || self.official() => Health::new(Found::NeedsSignIn)
                .because(format!("{} needs a key.", self.name), self.enter_key()),
            Err(e) => Health::broken(&e),
            _ => Health::new(Found::Unproven).because("Not checked yet.", check),
        }
    }
    async fn check(&self) -> Health {
        if self.go.is_some() {
            // Local metadata is never proof of a working or renewed subscription.
            return self.glance().await;
        }
        let own = self.official();
        match (self.key)() {
            Ok(None) if own && self.kind.key_page().is_some() => {
                return Health::new(Found::NeedsSignIn)
                    .because(format!("{} needs a key.", self.name), self.enter_key());
            }
            Err(e) => return Health::broken(&e),
            _ => {}
        }
        // OpenRouter shows its models to anyone, so ask about the key itself.
        let key = if self.kind == Kind::OpenRouter { self.get("/key").await.map(Some) } else { Ok(None) };
        let models = match key {
            Ok(_) => self.catalog(true).await,
            Err(e) => Err(e),
        };
        let mut h = Health::new(Found::Proven);
        h.capabilities = Some(self.capabilities());
        match models {
            Ok(m) if m.is_empty() => {
                h.found = Found::Broken;
                let mut fix = Fix::new(FixKind::AddModel, "Download a model, then check again");
                if self.kind == Kind::Ollama {
                    fix = fix.url("https://ollama.com/library");
                }
                h.because(format!("{} has no models yet.", self.name), fix)
            }
            Ok(m) => {
                h.models = m;
                h
            }
            Err(e) if e.code == Code::AuthRequired => {
                h.found = Found::NeedsSignIn;
                h.because(e.message, self.enter_key())
            }
            Err(e)
                if e.code == Code::Unavailable
                    && own
                    && matches!(self.kind, Kind::Ollama | Kind::LmStudio) =>
            {
                paths::load().await;
                self.not_running()
            }
            // A bare server without a model list can still answer. Only trying it tells.
            Err(e)
                if self.kind == Kind::Compatible && !matches!(e.code, Code::Unavailable | Code::Timeout) =>
            {
                h.found = Found::Unproven;
                let fix = Fix::new(FixKind::Test, "Choose a model by name and test it");
                h.because(format!("{} does not list its models.", self.name), fix)
            }
            Err(e) => Health::broken(&e),
        }
    }
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        match self.kind.key_page() {
            Some(url) => Ok(SignIn::Key { url: url.into() }),
            None => Ok(SignIn::Done),
        }
    }
}

/// Check an address the owner typed. Keys and conversations only travel encrypted, except inside
/// the owner's own network.
pub fn address(text: &str) -> Result<String> {
    let bad = |why: &str| Error::invalid(why).recovery("Use an address such as https://example.com/v1.");
    let u = Url::parse(text.trim()).map_err(|_| bad("That is not a web address."))?;
    if u.fragment().is_some() || u.path().split('/').any(|p| fault::scrub(p) != p) {
        return Err(bad("Use the server address without a key, password or fragment."));
    }
    if u.host_str().is_none() || !u.username().is_empty() || u.password().is_some() || u.query().is_some() {
        return Err(bad(
            "The address must be a plain web address without a name, password or question mark.",
        ));
    }
    match u.scheme() {
        "https" => {}
        "http" if is_near(&u) => {}
        "http" => return Err(bad("That address is not encrypted, so your key could be read on the way.")),
        _ => return Err(bad("The address must start with https://.")),
    }
    Ok(u.as_str().trim_end_matches('/').to_string())
}
/// This computer or the owner's own network.
fn is_near(u: &Url) -> bool {
    let host = u.host_str().unwrap_or_default().trim_matches(['[', ']']).to_lowercase();
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => {
            let shared = a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]); // Tailscale
            a.is_loopback() || a.is_private() || a.is_link_local() || shared
        }
        Ok(IpAddr::V6(a)) => a.is_loopback() || (a.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => {
            host == "localhost" || [".localhost", ".local", ".home.arpa"].iter().any(|s| host.ends_with(s))
        }
    }
}

fn now() -> Ms {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    t.map_or(0, |d| d.as_millis() as Ms)
}

#[cfg(test)]
mod tests {
    use super::address;
    #[test]
    fn keys_only_travel_encrypted_or_at_home() {
        assert_eq!(address("https://api.example.com/v1/").unwrap(), "https://api.example.com/v1");
        for ok in
            ["http://localhost:8080/v1", "http://192.168.1.5:1234", "http://[::1]:1", "http://studio.local:9"]
        {
            assert!(address(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://api.example.com",
            "ftp://x",
            "example.com",
            "https://me:pw@example.com",
            "http://8.8.8.8/v1",
            "http://localhost.evil.com",
        ] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }
}
