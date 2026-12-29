//! Shared state of the connect module: the catalogue, one HTTP client, sign-ins in progress and
//! refresh locks. Other modules reach it with `k.ext::<Hub>()`.

use crate::connection::Connection;
use crate::connector::{Conn, Connector};
use crate::manifest::{Manifest, OauthSpec};
use crate::oauth::Pending;
use chausar_kernel::{Code, Ctx, Error, Ms, Result, SECOND};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio_util::sync::CancellationToken;

pub struct Hub {
    pub http: reqwest::Client,
    catalog: BTreeMap<String, (Arc<dyn Connector>, Arc<Manifest>)>,
    pending: Mutex<HashMap<String, Pending>>,
    listeners: Mutex<HashMap<String, CancellationToken>>,
    refresh: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    refreshed: Mutex<HashMap<String, Ms>>,
    pub(crate) discord: crate::adapters::chat::discord::Gateway,
    pub mcp: crate::mcp::Manager,
    /// API addresses replaced for connectors that have no stored connection (tests, mirrors).
    bases: Mutex<HashMap<String, String>>,
    /// Let page fetches reach this computer and private networks. Off: agents must not reach
    /// the engine or the owner's router through a web page fetch.
    pub allow_private: std::sync::atomic::AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Hub {
    pub fn new(connectors: Vec<Arc<dyn Connector>>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Chausar/", env!("CARGO_PKG_VERSION"), " (+connectors)"))
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(60))
            // Provider calls carry saved keys: redirected only within the same site, and never onto
            // plain http elsewhere (`chausar_net::secret`). Addresses that come from outside never
            // use this client (see `chausar_net`).
            .redirect(chausar_net::secret::redirects())
            .build()
            .unwrap_or_default();
        let catalog = connectors
            .into_iter()
            .map(|c| {
                let m = Arc::new(c.manifest().clone());
                (m.id.clone(), (c, m))
            })
            .collect();
        Hub {
            http,
            catalog,
            pending: Mutex::default(),
            listeners: Mutex::default(),
            refresh: Mutex::default(),
            refreshed: Mutex::default(),
            discord: Default::default(),
            mcp: crate::mcp::Manager::default(),
            bases: Mutex::default(),
            allow_private: std::sync::atomic::AtomicBool::new(false),
        }
    }
    pub fn set_base(&self, connector: &str, url: &str) {
        lock(&self.bases).insert(connector.into(), url.into());
    }
    pub fn base_override(&self, connector: &str) -> Option<String> {
        lock(&self.bases).get(connector).cloned()
    }
    pub fn manifests(&self) -> impl Iterator<Item = &Arc<Manifest>> {
        self.catalog.values().map(|(_, m)| m)
    }
    pub fn connector(&self, id: &str) -> Result<(Arc<dyn Connector>, Arc<Manifest>)> {
        self.catalog.get(id).cloned().ok_or_else(|| {
            Error::new(Code::NotFound, format!("There is no connector called \"{id}\"."))
                .recovery("Use connectors.list to see what can be connected.")
        })
    }
    pub fn service_name(&self, id: &str) -> String {
        self.catalog.get(id).map_or_else(|| id.to_string(), |(_, m)| m.name.clone())
    }
    /// OAuth endpoints for a connection, with its overrides applied.
    pub fn oauth_spec(&self, c: &Connection) -> Result<OauthSpec> {
        let (_, m) = self.connector(&c.connector)?;
        let base = m
            .sign_in
            .iter()
            .find(|s| s.kind == c.method && s.oauth.is_some())
            .and_then(|s| s.oauth.clone())
            .ok_or_else(|| Error::invalid(format!("{} does not sign in that way.", m.name)))?;
        Ok(crate::oauth::spec_for(c, &base))
    }
    pub fn conn(self: &Arc<Self>, ctx: &Ctx, row: Connection) -> Result<Conn> {
        let (_, manifest) = self.connector(&row.connector)?;
        let ctx = ctx.k.ctx(ctx.actor.clone(), Some(&row.workspace_id)).with_cancel(ctx.cancel.clone());
        let c = Conn { ctx, row, hub: self.clone(), manifest };
        // Asked each time, so an address changed after the key was saved is caught too.
        carries_secrets(&c.row.config, c.row.method, Some(&c.base()))?;
        Ok(c)
    }
    pub(crate) fn pending(&self) -> MutexGuard<'_, HashMap<String, Pending>> {
        lock(&self.pending)
    }
    pub(crate) fn listeners(&self) -> MutexGuard<'_, HashMap<String, CancellationToken>> {
        lock(&self.listeners)
    }
    /// A retry must not overwrite another sign-in while its provider is identifying the
    /// account. Separate from refreshing: identifying can itself require a token refresh.
    pub(crate) fn sign_in_lock(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.refresh_lock(&format!("sign_in:{id}"))
    }
    pub(crate) fn refresh_lock(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.refresh).entry(id.to_string()).or_default().clone()
    }
    pub(crate) fn refreshed_recently(&self, id: &str, now: Ms) -> bool {
        lock(&self.refreshed).get(id).is_some_and(|t| now - t < 10 * SECOND)
    }
    pub(crate) fn mark_refreshed(&self, id: &str, now: Ms) {
        lock(&self.refreshed).insert(id.to_string(), now);
    }
}

/// Whether the addresses a connection sends its saved key or token to may carry it
/// (`chausar_net::secret`): its API address and its own sign-in addresses.
pub fn carries_secrets(
    config: &serde_json::Value,
    method: crate::manifest::SignInKind,
    base: Option<&str>,
) -> Result<()> {
    if method == crate::manifest::SignInKind::None {
        return Ok(());
    }
    let given = config.get("base_url").and_then(serde_json::Value::as_str);
    let oauth = ["token_url", "device_url"]
        .into_iter()
        .filter_map(|k| config.get("oauth").and_then(|o| o.get(k)).and_then(serde_json::Value::as_str));
    for a in base.into_iter().chain(given).chain(oauth).filter(|a| !a.trim().is_empty()) {
        chausar_net::secret::may_carry_text(a)?;
    }
    Ok(())
}
