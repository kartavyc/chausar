//! The running side: one Chrome per profile, started on first use and stopped when idle, with each
//! tab attached as a flat protocol session. Tabs and their addresses are in the database, so a
//! crash or restart only costs a relaunch: each page loads only when it is used again.

use crate::cdp::{Cdp, CdpEvent};
use crate::chrome::Chrome;
use crate::gate::{self, Gate};
use crate::model::{Dialog, DownloadEvent, DownloadMachine, HandoffMachine, TabEvent, load_tab};
use base64::Engine as _;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, MINUTE, NewEvent, Result, new_id};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio_util::sync::CancellationToken;

pub(crate) mod expiry;
mod idle;
mod profile;
pub(crate) mod recent;
mod stream;
mod view;

pub const VIEW_W: u32 = 1280;
pub const VIEW_H: u32 = 800;
/// Hosts whose frames are checks for people. Only the person answers them.
pub const CHALLENGE_HOSTS: &[&str] =
    &["recaptcha", "hcaptcha.com", "challenges.cloudflare.com", "arkoselabs", "funcaptcha", "captcha"];

/// One element a ref points at.
#[derive(Debug, Clone)]
pub struct NodeRef {
    /// Page or frame session that owns the node.
    pub session: String,
    pub backend: i64,
    pub role: String,
    pub name: String,
}

#[derive(Default)]
pub struct Refs {
    pub by_ref: HashMap<String, NodeRef>,
    pub by_node: HashMap<(String, i64), String>,
    // A new document (even at the same address) or hand-back discards the old identities.
    pub(crate) document: Arc<()>,
    location: Option<(String, u64)>,
    pub(crate) delivered: Option<crate::snapshot_delta::Baseline>,
    pub(crate) picker_id: std::sync::OnceLock<String>,
    pub(crate) batch: Option<crate::batch::Stamp>,
    pub(crate) site_reset: Option<crate::site_reset::Stamp>,
}
impl Refs {
    pub(crate) fn invalidate(&mut self) {
        *self = Self::default();
    }

    fn invalidate_access(&mut self) {
        // An added grant invalidates issued snapshots and in-flight checks. The owner
        // already had access, so their selection can still name the same live node.
        *self = Self {
            by_ref: std::mem::take(&mut self.by_ref),
            by_node: std::mem::take(&mut self.by_node),
            picker_id: std::mem::take(&mut self.picker_id),
            location: self.location.take(),
            ..Self::default()
        };
    }

    pub(crate) fn observe(&mut self, loader: &str, url: &str) {
        static ADDRESSES: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        let address = ADDRESSES.hash_one(url);
        if self.location.as_ref().is_some_and(|(previous, hash)| previous != loader || *hash != address) {
            self.invalidate();
        }
        self.location = Some((loader.into(), address));
    }

    pub(crate) fn retain(&mut self, visible: &HashSet<String>) {
        self.by_ref.retain(|r, _| visible.contains(r));
        self.by_node.retain(|_, r| visible.contains(r));
    }

    /// The same element keeps the same ref for as long as the page keeps it.
    pub fn assign(&mut self, session: &str, backend: i64, role: &str, name: &str) -> String {
        if let Some(r) = self.by_node.get(&(session.to_string(), backend)) {
            if self.by_ref.get(r).is_some_and(|node| node.role == role && node.name == name) {
                return r.clone();
            }
            self.by_ref.remove(r);
        }
        // Refs are tab-local in use. Give each one a different number, including after a
        // Chrome restart, so a ref pointed at the wrong tab cannot select another control.
        static NEXT: LazyLock<AtomicU64> =
            LazyLock::new(|| AtomicU64::new((uuid::Uuid::new_v4().as_u128() as u64) & ((1 << 40) - 1)));
        let r = format!("e{}", NEXT.fetch_add(1, Ordering::Relaxed));
        self.by_node.insert((session.to_string(), backend), r.clone());
        self.by_ref.insert(
            r.clone(),
            NodeRef { session: session.into(), backend, role: role.into(), name: name.into() },
        );
        r
    }
}

/// A child frame in another process, attached as its own session.
#[derive(Debug, Clone)]
pub struct Frame {
    pub session: String,
    pub target: String,
    pub url: String,
}

pub struct LiveTab {
    /// The agent that opened this tab, if any. Used only for idle cleanup.
    opened_by: Option<String>,
    recent: Mutex<recent::Activity>,
    pub id: String,
    pub workspace_id: String,
    pub profile_id: String,
    pub target: String,
    pub session: String,
    pub cdp: Arc<dyn Cdp>,
    pub refs: Mutex<Refs>,
    pub(crate) snapshot_capture: tokio::sync::Mutex<()>,
    view_document: Mutex<view::ViewDocument>,
    stream: stream::Stream,
    // Mirrors the durable handoff for the event pump. Never release the old target.
    suppress_capture: AtomicBool,
    view_capture: tokio::sync::Mutex<()>,
    pub(crate) location: Mutex<crate::location::Location>,
    pub(crate) control: tokio::sync::Mutex<Option<crate::foreground::Lease>>,
    pub(crate) sequence: tokio::sync::Mutex<()>,
    pub(crate) checkout: Mutex<Option<crate::checkout::Checkout>>,
    pub dialog: Mutex<Option<Dialog>>,
    pub frames: Mutex<Vec<Frame>>,
    /// Requests under way: id and when it started.
    pub inflight: Mutex<HashMap<String, i64>>,
    pub last_net: AtomicI64,
    /// Stop cleanup while a page sends data. A detached frame can leave a stale navigation in inflight.
    sending: Mutex<HashSet<String>>,
    /// Kernel time of the last use, independently of sibling pages.
    last_used: AtomicI64,
    /// Keep the session visible to Chrome events until Page.close finishes.
    unloading: AtomicBool,
    /// How many live views are open on this tab.
    pub watching: AtomicUsize,
    /// Changes only when control changes hands. A spectator may come and go during a press.
    pub(crate) control_generation: AtomicUsize,
    /// Changes on any viewer or control handoff, even when the count returns to the same value.
    pub(crate) view_generation: AtomicUsize,
    /// The tab this one was opened from.
    pub opener: Option<String>,
    /// It can tell the page that opened it something.
    pub heard: AtomicBool,
    /// Where it is now.
    pub url: Mutex<String>,
    /// Its frames that run in the page's own process, by id.
    pub inner: Mutex<HashSet<String>>,
    /// The owner has the tab and what it sends is theirs.
    pub person: AtomicBool,
    /// When an agent last did something on it, by the wall clock; 0 for never.
    pub acted: AtomicI64,
    pub network_failed: AtomicBool,
    /// Exact document whose response must be stripped of active content.
    direct_read: Mutex<Option<String>>,
    /// The controls whose use by an agent was held on this page, so that a slider or a list among them
    /// is used up already.
    pub tried: Mutex<HashSet<i64>>,
    /// An agent's last press here: what the page sends in the moments after it was caused by it.
    pub pressed: Mutex<Option<crate::gate::Press>>,
    /// What agents changed on the page shown (ticks, choices, typing, drags), for the owner to see
    /// when they take the tab.
    pub changes: Mutex<Vec<Change>>,
}

/// Something an agent changed on a page, as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Change {
    /// The control's label on the page.
    pub label: String,
    /// `ticked`, `not_ticked`, `chosen`, `typed` or `moved`.
    pub state: String,
    /// What it shows now, shortened; never for a password.
    pub value: Option<String>,
}
impl LiveTab {
    pub(crate) fn control_changed(&self) {
        self.control_generation.fetch_add(1, Ordering::SeqCst);
        self.view_generation.fetch_add(1, Ordering::SeqCst);
        lock(&self.refs).delivered = None;
    }
    pub(crate) fn expect_read(&self, url: &str) {
        *lock(&self.direct_read) = Some(url.to_owned());
    }

    pub(crate) fn take_read(&self, url: &str) -> bool {
        lock(&self.direct_read).take_if(|expected| expected == url).is_some()
    }

    pub fn address(&self) -> String {
        lock(&self.url).clone()
    }
    pub fn with_owner(&self) -> bool {
        self.person.load(Ordering::SeqCst)
    }
    pub fn has_frame(&self, id: &str) -> bool {
        self.target == id
            || lock(&self.inner).contains(id)
            || lock(&self.frames).iter().any(|f| f.target == id)
    }
}

struct Running {
    chrome: AsyncMutex<Option<Chrome>>,
    cdp: Arc<dyn Cdp>,
    stopping: CancellationToken,
    /// Finish synchronous gate writes before a reset clears their records.
    gate_writes: Mutex<()>,
    headless: bool,
    /// What may leave this browser.
    gate: Arc<Gate>,
    /// Workers shared by pages, which belong to no tab.
    workers: Mutex<HashSet<String>>,
    /// The address each worker runs from, by its session.
    from: Mutex<HashMap<String, String>>,
    last_used: AtomicI64,
}

#[derive(Default)]
pub struct Hub {
    running: Mutex<HashMap<String, Arc<Running>>>,
    tabs: Mutex<HashMap<String, Arc<LiveTab>>>,
    pub(crate) location_grants: crate::location::OriginGrants,
    profiles: Mutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    #[cfg(test)]
    forbid_launch: AtomicBool,
    /// New IDs must be visible to the opener before Chrome finishes attaching.
    attaching: Mutex<HashMap<String, tokio::sync::watch::Sender<()>>>,
}

/// Chrome, its tab admissions, and resetting its folder share one lock per managed profile ID.
#[must_use]
pub(crate) struct ProfileSession<'a> {
    hub: &'a Hub,
    id: &'a str,
    _lock: OwnedMutexGuard<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// Dropping the sender wakes every waiter, even if setup failed or was cancelled.
#[must_use]
pub(crate) struct Attachment<'a> {
    hub: &'a Hub,
    id: &'a str,
}

impl Drop for Attachment<'_> {
    fn drop(&mut self) {
        lock(&self.hub.attaching).remove(self.id);
    }
}

impl Hub {
    fn profile_lock(&self, id: &str) -> Arc<AsyncMutex<()>> {
        let mut profiles = lock(&self.profiles);
        if let Some(existing) = profiles.get(id).and_then(Weak::upgrade) {
            return existing;
        }
        profiles.retain(|_, entry| entry.strong_count() != 0);
        let entry = Arc::new(AsyncMutex::new(()));
        profiles.insert(id.into(), Arc::downgrade(&entry));
        entry
    }

    pub(crate) async fn profile_session<'a>(&'a self, id: &'a str) -> ProfileSession<'a> {
        ProfileSession { hub: self, id, _lock: self.profile_lock(id).lock_owned().await }
    }

    /// Hold callers until a new or restored page finishes attaching.
    pub(crate) fn attaching<'a>(&'a self, id: &'a str) -> Attachment<'a> {
        lock(&self.attaching).insert(id.to_string(), tokio::sync::watch::Sender::new(()));
        Attachment { hub: self, id }
    }

    async fn wait_for_attachment(&self, id: &str) {
        let pending = lock(&self.attaching).get(id).map(|sender| sender.subscribe());
        if let Some(mut receiver) = pending {
            let _ = receiver.changed().await;
        }
    }

    pub fn of(k: &Kernel) -> Result<Arc<Hub>> {
        k.ext::<Hub>().ok_or_else(|| Error::internal("browser hub not set up"))
    }
    pub fn is_live(&self, tab: &str) -> bool {
        lock(&self.tabs).get(tab).is_some_and(|t| !t.cdp.closed())
    }
    pub fn is_running(&self, profile: &str) -> bool {
        lock(&self.running).get(profile).is_some_and(|r| !r.stopping.is_cancelled() && !r.cdp.closed())
    }
    /// Chromium may leave wheel input pending on a background tab. Only the owner's
    /// explicit selection may change the active target, and never in a visible window.
    /// Check launch mode on the actual process, not the setting for its next start.
    pub(crate) async fn select_headless(&self, tab: &LiveTab) -> Result<()> {
        let embedded = lock(&self.running)
            .get(&tab.profile_id)
            .is_some_and(|r| r.headless && Arc::ptr_eq(&r.cdp, &tab.cdp));
        if embedded {
            tab.cdp.call(Some(&tab.session), "Page.bringToFront", json!({})).await?;
        }
        Ok(())
    }
    pub fn live(&self, tab: &str) -> Option<Arc<LiveTab>> {
        lock(&self.tabs).get(tab).filter(|t| !t.cdp.closed() && !t.unloading.load(Ordering::SeqCst)).cloned()
    }

    pub(crate) fn invalidate_profile_refs(&self, profile: &str, keep_elements: bool) {
        for tab in lock(&self.tabs).values().filter(|tab| tab.profile_id == profile) {
            let mut refs = lock(&tab.refs);
            if keep_elements {
                refs.invalidate_access();
            } else {
                refs.invalidate();
            }
        }
    }

    /// Other profiles, including a relaunched copy of this one, have a different connection.
    pub(crate) fn same_browser(&self, t: &LiveTab) -> Vec<Arc<LiveTab>> {
        lock(&self.tabs)
            .values()
            .filter(|other| {
                other.workspace_id == t.workspace_id
                    && other.profile_id == t.profile_id
                    && Arc::ptr_eq(&other.cdp, &t.cdp)
            })
            .cloned()
            .collect()
    }

    /// Restore only the requested tab, starting its profile if needed.
    pub(crate) async fn ensure(&self, c: &Ctx, tab_id: &str) -> Result<Arc<LiveTab>> {
        self.wait_for_attachment(tab_id).await;
        let k = &c.k;
        let ws = c.workspace()?;
        if let Some(t) = self.live(tab_id).filter(|t| t.workspace_id == ws) {
            self.used(&t, k);
            return Ok(t);
        }
        let profile = load(k, ws, tab_id)?.profile_id;
        let session = self.profile_session(&profile).await;
        let row = load(k, ws, tab_id)?;
        if row.state == crate::model::TabState::Closed {
            return Err(expiry::closed_error(&row));
        }
        crate::profiles::may_drive(c, &row)?;
        // Another caller could have restored this tab while we waited for admission.
        if let Some(t) = self.live(tab_id) {
            self.used(&t, k);
            return Ok(t);
        }
        // Never replay the saved URL of a stopped handoff. It is the page from
        // before private entry, and loading it could repeat a checkout.
        if row.private_entry() {
            return Err(crate::handoff::stopped());
        }
        k.db().write(|tx| {
            tx.execute(
                "UPDATE browser_tabs SET idle_close_at=NULL WHERE id=? AND idle_close_at IS NOT NULL",
                [tab_id],
            )?;
            Ok(())
        })?;
        let _attaching = self.attaching(tab_id);
        session.open_tab(k, ws, tab_id, &row.url, row.opener).await
    }

    /// The tab, the tabs it was opened from and every window opened from any of them: one family.
    pub fn family(&self, t: &LiveTab) -> Vec<String> {
        let tabs: Vec<Arc<LiveTab>> =
            lock(&self.tabs).values().filter(|x| x.profile_id == t.profile_id).cloned().collect();
        let root = |id: &str| {
            let mut at = id.to_string();
            for _ in 0..8 {
                match tabs.iter().find(|x| x.id == at).and_then(|x| x.opener.clone()) {
                    Some(o) if tabs.iter().any(|x| x.id == o) => at = o,
                    _ => break,
                }
            }
            at
        };
        let mine = root(&t.id);
        let mut out: Vec<String> =
            tabs.iter().filter(|x| root(&x.id) == mine).map(|x| x.id.clone()).collect();
        if !out.contains(&t.id) {
            out.push(t.id.clone());
        }
        out
    }

    /// What may leave a profile's browser, running or not.
    pub fn gate(&self, k: &Kernel, ws: &str, profile: &str) -> Result<Arc<Gate>> {
        if let Some(r) = lock(&self.running).get(profile).filter(|r| !r.stopping.is_cancelled()) {
            return Ok(r.gate.clone());
        }
        Gate::load(k, ws, profile)
    }

    /// Whether the owner is using the same site in another tab of this browser.
    pub fn owner_is_on(&self, t: &LiveTab, url: &str) -> bool {
        let site = gate::base(url);
        let tabs = lock(&self.tabs);
        tabs.values().any(|o| {
            o.id != t.id && o.profile_id == t.profile_id && o.with_owner() && gate::base(&o.address()) == site
        })
    }

    pub(crate) fn used(&self, t: &LiveTab, k: &Kernel) {
        t.last_used.store(k.now(), Ordering::SeqCst);
        self.touch(&t.profile_id, k);
    }

    fn touch(&self, profile: &str, k: &Kernel) {
        if let Some(r) = lock(&self.running).get(profile) {
            r.last_used.store(k.now(), Ordering::SeqCst);
        }
    }
}

impl Hub {
    async fn restore(
        &self,
        k: &Kernel,
        ws: &str,
        profile: &str,
        id: &str,
        url: &str,
        opener: Option<String>,
    ) -> Result<Arc<LiveTab>> {
        let cdp = lock(&self.running)
            .get(profile)
            .map(|r| r.cdp.clone())
            .ok_or_else(|| Error::unavailable("The browser is not running."))?;
        let target = cdp.call(None, "Target.createTarget", json!({"url": "about:blank"})).await?["targetId"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let t = self.attach(k, ws, profile, id, &target, opener, false, cdp).await?;
        // Nobody knows any more who did what on it.
        t.acted.store(1, Ordering::SeqCst);
        if !url.is_empty() && url != "about:blank" {
            *lock(&t.url) = url.into();
            let reply = t.cdp.call(Some(&t.session), "Page.navigate", json!({"url": url})).await?;
            t.network_failed
                .store(reply["errorText"].as_str().is_some_and(crate::network::failed), Ordering::SeqCst);
        }
        Ok(t)
    }

    #[allow(clippy::too_many_arguments)]
    async fn attach(
        &self,
        k: &Kernel,
        ws: &str,
        profile: &str,
        id: &str,
        target: &str,
        opener: Option<String>,
        heard: bool,
        cdp: Arc<dyn Cdp>,
    ) -> Result<Arc<LiveTab>> {
        let session = cdp
            .call(None, "Target.attachToTarget", json!({"targetId": target, "flatten": true}))
            .await?["sessionId"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        for (m, p) in [
            ("Page.enable", json!({})),
            ("Network.enable", json!({})),
            // A page's requests are the page's, not a service worker's that any tab may use (rule 5).
            ("Network.setBypassServiceWorker", json!({"bypass": true})),
            ("DOM.enable", json!({})),
            (
                "Emulation.setDeviceMetricsOverride",
                json!({"width": VIEW_W, "height": VIEW_H, "deviceScaleFactor": 1, "mobile": false}),
            ),
            (
                "Target.setAutoAttach",
                json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
            ),
            ("Page.setInterceptFileChooserDialog", json!({"enabled": false})),
        ] {
            cdp.call(Some(&session), m, p).await?;
        }
        let checkout =
            opener.as_deref().and_then(|id| self.live(id)).as_deref().and_then(crate::checkout::inherited);
        let row = load(k, ws, id);
        let checkout = if checkout.is_none()
            && row.as_ref().is_ok_and(|row| row.reason.as_deref() == Some(crate::checkout::REASON))
        {
            Some(crate::checkout::Checkout::Private(None))
        } else {
            checkout
        };
        let t = Arc::new(LiveTab {
            opened_by: row.as_ref().ok().and_then(|r| r.agent_id.clone()),
            recent: Mutex::default(),
            id: id.into(),
            workspace_id: ws.into(),
            profile_id: profile.into(),
            target: target.into(),
            session,
            cdp,
            refs: Mutex::default(),
            snapshot_capture: tokio::sync::Mutex::default(),
            view_document: Mutex::default(),
            stream: Default::default(),
            suppress_capture: AtomicBool::new(row.is_err() || row.is_ok_and(|row| row.private_entry())),
            view_capture: tokio::sync::Mutex::default(),
            location: Default::default(),
            control: Default::default(),
            sequence: tokio::sync::Mutex::default(),
            checkout: Mutex::new(checkout),
            dialog: Mutex::default(),
            frames: Mutex::default(),
            inflight: Mutex::default(),
            last_net: AtomicI64::new(0),
            sending: Mutex::default(),
            last_used: AtomicI64::new(k.now()),
            unloading: AtomicBool::new(false),
            watching: AtomicUsize::new(0),
            control_generation: AtomicUsize::new(0),
            view_generation: AtomicUsize::new(0),
            opener,
            url: Mutex::default(),
            inner: Mutex::default(),
            person: AtomicBool::new(false),
            heard: AtomicBool::new(heard),
            acted: AtomicI64::new(0),
            network_failed: AtomicBool::new(false),
            direct_read: Mutex::default(),
            tried: Mutex::default(),
            pressed: Mutex::default(),
            changes: Mutex::default(),
        });
        lock(&self.tabs).insert(id.to_string(), t.clone());
        crate::location::install(&t).await?;
        // The frames a window had before it was found.
        frames_of(&t, &t.session).await;
        Ok(t)
    }

    /// Drop the old Chrome target, including its in-tab history, before releasing verification.
    pub(crate) async fn discard_checkout(&self, t: &Arc<LiveTab>) -> Result<()> {
        {
            let mut tabs = lock(&self.tabs);
            if !tabs.get(&t.id).is_some_and(|live| Arc::ptr_eq(t, live)) {
                return Err(crate::checkout::unavailable());
            }
            tabs.remove(&t.id);
        }
        match t.cdp.call(None, "Target.closeTarget", json!({"targetId":t.target})).await {
            Ok(result) if result["success"] == true => Ok(()),
            _ => {
                lock(&self.tabs).entry(t.id.clone()).or_insert_with(|| t.clone());
                Err(crate::checkout::unavailable())
            }
        }
    }

    pub async fn close_tab(&self, id: &str) {
        self.wait_for_attachment(id).await;
        let t = lock(&self.tabs).remove(id);
        if let Some(t) = t {
            let _ = t.cdp.call(None, "Target.closeTarget", json!({"targetId": t.target})).await;
        }
    }

    /// The hosts a running browser holds cookies for, as Chrome says; `None` when it is not running.
    pub async fn cookie_hosts(&self, profile: &str) -> Option<Vec<String>> {
        let r = lock(&self.running).get(profile).cloned()?;
        let v = r.cdp.call(None, "Storage.getCookies", json!({})).await.ok()?;
        let mut out: Vec<String> = v["cookies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["domain"].as_str().map(|d| d.trim_start_matches('.').to_string()))
            .collect();
        out.sort();
        out.dedup();
        Some(out)
    }

    /// Close a profile's browser. Its tabs stay open in the database and come back on next use.
    pub async fn stop_profile(&self, profile: &str) {
        if let Err(error) = self.profile_session(profile).await.stop().await {
            tracing::warn!(%profile, ?error, "could not stop browser");
        }
    }

    pub fn running_profiles(&self) -> Vec<String> {
        lock(&self.running).keys().cloned().collect()
    }
    pub async fn stop_all(&self) {
        for p in self.running_profiles() {
            self.stop_profile(&p).await;
        }
    }
}

/// Wall-clock milliseconds, for timing the page (never the kernel's test clock).
pub fn wall() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn profile_dir(k: &Kernel, profile: &str) -> Result<PathBuf> {
    if profile.is_empty() || !profile.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(Error::invalid("That profile id is not valid."));
    }
    Ok(k.home().dir("browser")?.join("profiles").join(profile))
}

fn site_permissions(k: &Kernel, profile: &str) -> Result<Vec<(String, String, String)>> {
    k.db().read(|c| {
        let mut q =
            c.prepare("SELECT origin, permission, setting FROM browser_site_permissions WHERE profile_id=?")?;
        Ok(q.query_map([profile], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    })
}

fn tab_by_session(hub: &Hub, cdp: &Arc<dyn Cdp>, session: &str) -> Option<Arc<LiveTab>> {
    lock(&hub.tabs).values().find(|t| Arc::ptr_eq(&t.cdp, cdp) && t.session == session).cloned()
}
/// The tab a session belongs to: its page's own, or that of a frame in it.
fn tab_of(hub: &Hub, cdp: &Arc<dyn Cdp>, session: &str) -> Option<Arc<LiveTab>> {
    let of = |t: &&Arc<LiveTab>| {
        Arc::ptr_eq(&t.cdp, cdp)
            && (t.session == session || lock(&t.frames).iter().any(|f| f.session == session))
    };
    lock(&hub.tabs).values().find(of).cloned()
}
fn tab_by_target(hub: &Hub, cdp: &Arc<dyn Cdp>, target: &str) -> Option<Arc<LiveTab>> {
    lock(&hub.tabs).values().find(|t| Arc::ptr_eq(&t.cdp, cdp) && t.target == target).cloned()
}

/// The frames of a page or of a frame in another process that share its process.
async fn frames_of(t: &LiveTab, session: &str) {
    fn walk(n: &Value, out: &mut Vec<String>) {
        out.extend(n["frame"]["id"].as_str().map(str::to_string));
        n["childFrames"].as_array().into_iter().flatten().for_each(|c| walk(c, out));
    }
    let mut ids = Vec::new();
    if let Ok(v) = t.cdp.call(Some(session), "Page.getFrameTree", json!({})).await {
        walk(&v["frameTree"], &mut ids);
    }
    lock(&t.inner).extend(ids);
}

/// Answer Chrome about every request it asks about, until it closes. On its own, so that nothing
/// else this browser is busy with keeps a page waiting.
async fn guard(
    k: Kernel,
    hub: Arc<Hub>,
    running: Arc<Running>,
    mut rx: tokio::sync::broadcast::Receiver<CdpEvent>,
) {
    use tokio::sync::broadcast::error::RecvError;
    // Windows as they are opened, by target: who opened them, and whether it hears from them.
    let mut windows: HashMap<String, (String, bool)> = HashMap::new();
    loop {
        let next = tokio::select! {
            _ = running.stopping.cancelled() => break,
            event = rx.recv() => event,
        };
        let ev = match next {
            Ok(e) if e.method == "Fetch.requestPaused" => e,
            Ok(e) if e.method == "Target.targetCreated" => {
                let i = &e.params["targetInfo"];
                if let (Some(t), Some(by)) = (i["targetId"].as_str(), i["openerId"].as_str()) {
                    windows.insert(t.into(), (by.into(), i["canAccessOpener"] == true));
                }
                continue;
            }
            Ok(e) if e.method == "Target.targetDestroyed" => {
                e.params["targetId"].as_str().and_then(|t| windows.remove(t));
                continue;
            }
            Ok(_) => continue,
            Err(RecvError::Lagged(n)) => {
                // A page may wait for an answer that never comes; nothing leaves by it.
                tracing::warn!(missed = n, "the browser asked faster than it was answered");
                continue;
            }
            Err(RecvError::Closed) => break,
        };
        let (k, hub, running) = (k.clone(), hub.clone(), running.clone());
        let new = ev.params["frameId"].as_str().and_then(|f| windows.get(f)).cloned();
        tokio::spawn(async move {
            let (gate, cdp) = (&running.gate, &running.cdp);
            let frame = ev.params["frameId"].as_str().unwrap_or("").to_string();
            let tabs = || -> Vec<Arc<LiveTab>> {
                lock(&hub.tabs).values().filter(|t| Arc::ptr_eq(&t.cdp, cdp)).cloned().collect()
            };
            if gate::answered(&ev.params) {
                let mut a = gate::coming_back(gate, &tabs(), &ev.params);
                // Chrome takes a policy from headers given with the whole answer, not from headers
                // changed on the way: the page is handed over again, as it came, with one more.
                if a.params.get("responseHeaders").is_some() {
                    let id = json!({"requestId": ev.params["requestId"]});
                    match cdp.call(ev.session.as_deref(), "Fetch.getResponseBody", id).await {
                        Ok(b) => {
                            let body = match b["base64Encoded"].as_bool() {
                                Some(true) => b["body"].as_str().unwrap_or("").to_string(),
                                _ => base64::engine::general_purpose::STANDARD
                                    .encode(b["body"].as_str().unwrap_or("").as_bytes()),
                            };
                            a.method = "Fetch.fulfillRequest";
                            a.params["body"] = json!(body);
                        }
                        // Not read: it is not let through without the policy.
                        Err(_) => {
                            a.method = "Fetch.failRequest";
                            a.params = json!({"requestId": ev.params["requestId"], "errorReason": "Aborted"});
                        }
                    }
                }
                let _ = cdp.call(ev.session.as_deref(), a.method, a.params).await;
                return;
            }
            if new.is_none() && (gate::matters(&ev.params, true) || ev.params["resourceType"] == "Document") {
                // A frame or a window that was made just now is not known yet.
                for _ in 0..40 {
                    let worker = lock(&running.workers).contains(&frame);
                    if worker || tabs().iter().any(|t| t.has_frame(&frame)) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
            }
            // Noted before the page is let load, so nothing on it runs on a site not yet known.
            {
                let _writes = lock(&running.gate_writes);
                if running.stopping.is_cancelled() {
                    return;
                }
                if let Err(e) = gate.passes(&k, &ev.params, &gate::chain(&tabs(), &frame, &new), &new) {
                    tracing::warn!(error = ?e, "could not note where somebody is signed in");
                }
            }
            // Where it goes counts (rule 2): which sites this browser holds a cookie for, asked of
            // Chrome when a page sends to a site of another.
            if gate::matters(&ev.params, true)
                && gate::elsewhere(&ev.params)
                && let Ok(v) = cdp.call(None, "Storage.getCookies", json!({})).await
            {
                let sites = v["cookies"].as_array().into_iter().flatten();
                let sites = sites.filter_map(|c| c["domain"].as_str());
                gate.jar(
                    sites.map(|d| gate::base(&format!("http://{}/", d.trim_start_matches('.')))).collect(),
                );
            }
            let a = {
                let _writes = lock(&running.gate_writes);
                if running.stopping.is_cancelled() {
                    return;
                }
                let a = gate::answer(gate, &tabs(), &ev.params, &new);
                if let Err(e) = gate.save(&k) {
                    tracing::warn!(error = ?e, "could not write down what was held");
                }
                if a.owner_on.is_some()
                    && let Err(e) = gate.used_by_owner(&k)
                {
                    tracing::warn!(error = ?e, "could not note where the owner is signed in");
                }
                a
            };
            let _ = cdp.call(ev.session.as_deref(), a.method, a.params).await;
        });
    }
}

/// Follow one browser's events until it closes.
#[allow(clippy::too_many_arguments)]
async fn pump(
    k: Kernel,
    hub: Arc<Hub>,
    profile: String,
    ws: String,
    cdp: Arc<dyn Cdp>,
    downloads: PathBuf,
    stopping: CancellationToken,
    mut rx: tokio::sync::broadcast::Receiver<CdpEvent>,
) {
    let mut pending_downloads: HashMap<String, (String, Option<String>)> = HashMap::new();
    loop {
        let next = tokio::select! {
            _ = stopping.cancelled() => return,
            event = rx.recv() => event,
        };
        let ev: CdpEvent = match next {
            Ok(e) => e,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                // A lost event could have been a navigation or frame detachment.
                for tab in lock(&hub.tabs).values().filter(|t| Arc::ptr_eq(&t.cdp, &cdp)) {
                    lock(&tab.refs).invalidate();
                }
                continue;
            }
            Err(_) => break,
        };
        if let Err(e) = handle(&k, &hub, &profile, &ws, &cdp, &downloads, &mut pending_downloads, ev).await {
            tracing::debug!(error = ?e, "browser event not handled");
        }
    }
    lock(&hub.tabs).retain(|_, t| !Arc::ptr_eq(&t.cdp, &cdp));
    k.signal(Some(&ws), &format!("browser:{profile}"), "stopped", json!({}));
}

#[allow(clippy::too_many_arguments)]
async fn handle(
    k: &Kernel,
    hub: &Arc<Hub>,
    profile: &str,
    ws: &str,
    cdp: &Arc<dyn Cdp>,
    downloads: &std::path::Path,
    pending: &mut HashMap<String, (String, Option<String>)>,
    ev: CdpEvent,
) -> Result<()> {
    let p = &ev.params;
    match ev.method.as_str() {
        "Target.targetInfoChanged" => {
            let info = &p["targetInfo"];
            if let Some(t) = info["targetId"].as_str().and_then(|id| tab_by_target(hub, cdp, id)) {
                let (url, title) = (info["url"].as_str().unwrap_or(""), info["title"].as_str().unwrap_or(""));
                if !url.is_empty() {
                    *lock(&t.url) = url.into();
                }
                if !t.protected() && !crate::checkout::tracking(&t) {
                    remember(k, ws, &t.id, url, title)?;
                }
            }
        }
        "Target.targetCreated" => {
            let info = &p["targetInfo"];
            if matches!(info["type"].as_str(), Some("service_worker" | "shared_worker"))
                && let (Some(id), Some(r)) = (info["targetId"].as_str(), lock(&hub.running).get(profile))
                && Arc::ptr_eq(&r.cdp, cdp)
            {
                lock(&r.workers).insert(id.into());
                // To hear of its web sockets.
                let (cdp, to) = (cdp.clone(), json!({"targetId": id, "flatten": true}));
                tokio::spawn(async move {
                    let _ = cdp.call(None, "Target.attachToTarget", to).await;
                });
            }
            let (Some(target), Some(opener)) = (info["targetId"].as_str(), info["openerId"].as_str()) else {
                return Ok(());
            };
            if info["type"] != "page" {
                return Ok(());
            }
            // A queued event from a stopped browser cannot admit a tab into a restarted profile.
            let _session = hub.profile_session(profile).await;
            if cdp.closed() || tab_by_target(hub, cdp, target).is_some() {
                return Ok(());
            }
            let Some(parent) = tab_by_target(hub, cdp, opener) else { return Ok(()) };
            if parent.workspace_id != ws || parent.profile_id != profile {
                return Ok(());
            }
            // A new target must not escape a private handoff as an agent-driven tab.
            if parent.protected() {
                let _ = cdp.call(None, "Target.closeTarget", json!({"targetId":target})).await;
                return Ok(());
            }
            // A popup or a link opened in a new tab: it becomes a tab of its own, for the same driver.
            let id = new_id("tab");
            let attaching = hub.attaching(&id);
            let url = info["url"].as_str().unwrap_or("").to_string();
            let public_url = if crate::checkout::tracking(&parent) { "about:blank" } else { &url };
            let admitted = k.db().write(|tx| {
                let n = tx.execute(
                    "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,opener,created_at,updated_at,conversation_id,chat_isolated)
                     SELECT ?,t.workspace_id,t.profile_id,t.agent_id,?,'','agent',?,?,?,t.conversation_id,t.chat_isolated FROM browser_tabs t
                     JOIN browser_profiles p ON p.id=t.profile_id AND p.workspace_id=t.workspace_id
                     WHERE t.id=? AND t.workspace_id=? AND t.profile_id=? AND t.state!='closed'",
                    params![id, public_url, parent.id, tx.now, tx.now, parent.id, ws, profile],
                )?;
                if n != 0 {
                    tx.emit(NewEvent::new(ws, "browser_tabs", "created", &id, json!({"opener": parent.id, "url": public_url})))?;
                }
                Ok(n != 0)
            })?;
            if !admitted {
                return Ok(());
            }
            let heard = info["canAccessOpener"] == true;
            let t =
                hub.attach(k, ws, profile, &id, target, Some(parent.id.clone()), heard, cdp.clone()).await?;
            if lock(&t.url).is_empty() {
                *lock(&t.url) = url.clone();
            }
            if crate::checkout::tracking(&t) {
                crate::checkout::monitor(k, hub, &t);
            }
            drop(attaching);
            k.signal(Some(ws), &parent.id, "popup", json!({"tab": id, "url": public_url}));
        }
        "Target.targetDestroyed" => {
            let _session = hub.profile_session(profile).await;
            if let Some(t) = p["targetId"].as_str().and_then(|id| tab_by_target(hub, cdp, id)) {
                lock(&hub.tabs).remove(&t.id);
                k.db().write(|tx| {
                    let state: String =
                        tx.query_row("SELECT state FROM browser_tabs WHERE id=?", [&t.id], |r| r.get(0))?;
                    if state != "closed" {
                        tx.advance::<HandoffMachine>(&t.id, TabEvent::Close, Some("the page closed itself"))?;
                    }
                    Ok(())
                })?;
            }
        }
        "Target.attachedToTarget" => {
            let info = &p["targetInfo"];
            if matches!(info["type"].as_str(), Some("worker" | "service_worker" | "shared_worker"))
                && let Some(s) = p["sessionId"].as_str()
            {
                if let Some(r) = lock(&hub.running).get(profile).filter(|r| Arc::ptr_eq(&r.cdp, cdp)) {
                    lock(&r.from).insert(s.into(), info["url"].as_str().unwrap_or("").into());
                }
                let (cdp, s) = (cdp.clone(), s.to_string());
                tokio::spawn(async move {
                    let auto = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
                    let _ = cdp.call(Some(&s), "Network.enable", json!({})).await;
                    let _ = cdp.call(Some(&s), "Target.setAutoAttach", auto).await;
                });
            }
            if info["type"] == "iframe"
                && let (Some(parent), Some(s)) =
                    (ev.session.as_deref().and_then(|s| tab_of(hub, cdp, s)), p["sessionId"].as_str())
            {
                lock(&parent.frames).push(Frame {
                    session: s.into(),
                    target: info["targetId"].as_str().unwrap_or("").into(),
                    url: info["url"].as_str().unwrap_or("").into(),
                });
                for (m, v) in [
                    ("DOM.enable", json!({})),
                    ("Page.enable", json!({})),
                    ("Network.enable", json!({})),
                    ("Network.setBypassServiceWorker", json!({"bypass": true})),
                    // A frame in that frame, of yet another site.
                    (
                        "Target.setAutoAttach",
                        json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
                    ),
                ] {
                    let _ = cdp.call(Some(s), m, v).await;
                }
                frames_of(&parent, s).await;
            }
        }
        "Runtime.executionContextCreated"
        | "Runtime.executionContextDestroyed"
        | "Runtime.executionContextsCleared"
        | "Runtime.bindingCalled" => {
            if let Some(t) = ev.session.as_deref().and_then(|s| tab_by_session(hub, cdp, s)) {
                crate::location::event(k, &t, &ev.method, p);
            }
        }
        "Page.frameAttached" => {
            if let (Some(t), Some(id)) =
                (ev.session.as_deref().and_then(|s| tab_of(hub, cdp, s)), p["frameId"].as_str())
            {
                lock(&t.inner).insert(id.into());
            }
        }
        "Target.detachedFromTarget" => {
            if let Some(s) = p["sessionId"].as_str() {
                for t in lock(&hub.tabs).values().filter(|t| Arc::ptr_eq(&t.cdp, cdp)) {
                    let mut frames = lock(&t.frames);
                    let count = frames.len();
                    frames.retain(|f| f.session != s);
                    if frames.len() != count {
                        lock(&t.refs).invalidate();
                    }
                }
                if let Some(r) = lock(&hub.running).get(profile).filter(|r| Arc::ptr_eq(&r.cdp, cdp)) {
                    lock(&r.from).remove(s);
                }
            }
        }
        "Page.navigatedWithinDocument" => {
            // A single-page app can keep the same nodes while showing another record.
            if let Some(t) = ev.session.as_deref().and_then(|s| tab_of(hub, cdp, s)) {
                if p["frameId"] == t.target {
                    view::navigated(k, hub, &t, json!({}));
                } else {
                    lock(&t.refs).invalidate();
                }
            }
        }
        "Page.frameDetached" => {
            if let Some(t) = ev.session.as_deref().and_then(|s| tab_of(hub, cdp, s)) {
                lock(&t.refs).invalidate();
            }
        }
        "Page.frameNavigated" => {
            let f = &p["frame"];
            let Some(t) = ev.session.as_deref().and_then(|s| tab_by_session(hub, cdp, s)) else {
                // A child frame session navigated: keep its address current.
                if let Some(s) = ev.session.as_deref()
                    && let Some(t) = tab_of(hub, cdp, s)
                {
                    for fr in lock(&t.frames)
                        .iter_mut()
                        .filter(|fr| fr.session == s && f["id"] == fr.target.as_str())
                    {
                        fr.url = f["url"].as_str().unwrap_or("").into();
                    }
                    lock(&t.refs).invalidate();
                }
                return Ok(());
            };
            if f.get("parentId").is_none() {
                lock(&t.tried).clear();
                let url = f["url"].as_str().unwrap_or("");
                *lock(&t.url) = url.into();
                *lock(&t.dialog) = None;
                if crate::checkout::tracking(&t) {
                    view::navigated(k, hub, &t, json!({}));
                } else {
                    view::navigated(k, hub, &t, json!({"url":url}));
                }
                if !t.protected()
                    && !crate::checkout::tracking(&t)
                    && (url.starts_with("http") || url.starts_with("file"))
                {
                    k.db().write(|tx| {
                        tx.execute(
                            "INSERT INTO browser_history(tab_id,workspace_id,url,title,at)
                            SELECT id,workspace_id,?3,'',?4 FROM browser_tabs WHERE id=?1 AND workspace_id=?2
                              AND (state='agent' OR (state='person' AND reason IS NULL))",
                            params![t.id, ws, url, tx.now],
                        )?;
                        Ok(())
                    })?;
                }
            } else {
                lock(&t.refs).invalidate();
            }
        }
        "Page.javascriptDialogOpening" => {
            if let Some(t) = ev.session.as_deref().and_then(|s| tab_by_session(hub, cdp, s)) {
                let d = Dialog {
                    kind: p["type"].as_str().unwrap_or("alert").into(),
                    message: p["message"].as_str().unwrap_or("").into(),
                };
                if !t.protected() && !crate::checkout::tracking(&t) {
                    k.signal(Some(ws), &t.id, "dialog", json!(d));
                }
                *lock(&t.dialog) = Some(d);
                lock(&t.refs).delivered = None;
            }
        }
        "Page.javascriptDialogClosed" => {
            if let Some(t) = ev.session.as_deref().and_then(|s| tab_by_session(hub, cdp, s)) {
                *lock(&t.dialog) = None;
            }
        }
        "Network.webSocketCreated" | "Network.webSocketFrameSent" | "Network.webSocketFrameReceived" => {
            let Some(s) = ev.session.as_deref() else { return Ok(()) };
            let Some(r) = lock(&hub.running).get(profile).filter(|r| Arc::ptr_eq(&r.cdp, cdp)).cloned()
            else {
                return Ok(());
            };
            let frame = |t: &Arc<LiveTab>| {
                let f = lock(&t.frames);
                f.iter().find(|f| f.session == s).map(|f| f.url.clone()).unwrap_or_else(|| t.address())
            };
            let worker = lock(&r.from).get(s).cloned();
            if let Some(from) = worker.or_else(|| tab_of(hub, cdp, s).as_ref().map(frame)) {
                r.gate.line(&from, p["url"].as_str());
            }
        }
        "Network.requestWillBeSent" => {
            if let (Some(t), Some(id)) =
                (ev.session.as_deref().and_then(|s| tab_of(hub, cdp, s)), p["requestId"].as_str())
            {
                if matches!(p["request"]["method"].as_str(), Some("POST" | "PUT" | "PATCH")) {
                    lock(&t.sending).insert(id.to_owned());
                    hub.used(&t, k);
                }
                lock(&t.inflight).insert(id.to_string(), wall());
                t.last_net.store(wall(), Ordering::SeqCst);
            }
        }
        "Network.loadingFinished" | "Network.loadingFailed" => {
            // A frame's request can finish on the frame's own session.
            if let Some(id) = p["requestId"].as_str() {
                for t in lock(&hub.tabs).values().filter(|t| Arc::ptr_eq(&t.cdp, cdp)) {
                    lock(&t.sending).remove(id);
                    if lock(&t.inflight).remove(id).is_some() {
                        t.last_net.store(wall(), Ordering::SeqCst);
                    }
                }
            }
        }
        "Page.screencastFrame" => {
            if let Some(s) = ev.session.as_deref() {
                let _ =
                    cdp.call(Some(s), "Page.screencastFrameAck", json!({"sessionId": p["sessionId"]})).await;
                if let Some(t) = tab_by_session(hub, cdp, s)
                    && let Some(document) = t.screencast_document(&p["metadata"])
                {
                    t.publish(k, json!({"document":document, "data": p["data"], "width": p["metadata"]["deviceWidth"], "height": p["metadata"]["deviceHeight"], "at": p["metadata"]["timestamp"]}), false);
                }
            }
        }
        "Browser.downloadWillBegin" => {
            let guid = p["guid"].as_str().unwrap_or("").to_string();
            let name = p["suggestedFilename"].as_str().unwrap_or("download").to_string();
            let url = p["url"].as_str().unwrap_or("").to_string();
            let tab = p["frameId"]
                .as_str()
                .and_then(|f| lock(&hub.tabs).values().find(|t| t.has_frame(f)).cloned());
            if tab.as_ref().is_some_and(|t| t.protected()) {
                let _ = cdp.call(None, "Browser.cancelDownload", json!({"guid":guid})).await;
                return Ok(());
            }
            let tab = tab.map(|t| t.id.clone());
            let id = new_id("dl");
            k.db().write(|tx| {
                tx.execute(
                    "INSERT INTO browser_downloads(id,tab_id,workspace_id,url,name,state,created_at,updated_at) VALUES(?,?,?,?,?,'saving',?,?)",
                    params![id, tab, ws, url, name, tx.now, tx.now],
                )?;
                Ok(())
            })?;
            pending.insert(guid, (id, tab));
        }
        "Browser.downloadProgress" => {
            let guid = p["guid"].as_str().unwrap_or("");
            let state = p["state"].as_str().unwrap_or("");
            if state == "inProgress" {
                return Ok(());
            }
            let Some((id, tab)) = pending.remove(guid) else { return Ok(()) };
            let src = downloads.join(guid);
            let name: String = k.db().read(|c| {
                Ok(c.query_row("SELECT name FROM browser_downloads WHERE id=?", [&id], |r| r.get(0))?)
            })?;
            let saved = if state == "completed" {
                let safe: String = name
                    .chars()
                    .map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '_' } else { c })
                    .collect();
                let target = format!("Downloads/{}", safe.trim_start_matches('.'));
                k.ctx(Actor::system("browser"), Some(ws)).call("files.adopt", json!({"disk_path": src.to_string_lossy(), "path": target, "note": "downloaded in the browser"})).await
            } else {
                Err(Error::unavailable("The download was cancelled."))
            };
            k.db().write(|tx| {
                match &saved {
                    Ok(f) => {
                        tx.execute(
                            "UPDATE browser_downloads SET file_id=?, path=? WHERE id=?",
                            params![f["id"].as_str(), f["path"].as_str(), id],
                        )?;
                        tx.advance::<DownloadMachine>(&id, DownloadEvent::Finish, None)?;
                    }
                    Err(e) => {
                        tx.advance::<DownloadMachine>(&id, DownloadEvent::Fail, Some(&e.message))?;
                    }
                }
                Ok(())
            })?;
            if let Some(t) = tab {
                k.signal(
                    Some(ws),
                    &t,
                    "download",
                    json!({"id": id, "ok": saved.is_ok(), "file": saved.ok()}),
                );
            }
        }
        _ => {}
    }
    Ok(())
}

/// Stop idle browsers every half minute.
pub fn start_sweeper(k: Kernel) {
    tokio::spawn(async move {
        let stop = k.stopping();
        loop {
            tokio::select! {
                _ = stop.cancelled() => {
                    if let Ok(h) = Hub::of(&k) { h.stop_all().await; }
                    return;
                }
                _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {}
            }
            let minutes = k
                .db()
                .read(|c| chausar_kernel::base::setting(c, "browser.idle_minutes"))
                .ok()
                .flatten()
                .and_then(|v| v.as_i64())
                .unwrap_or(10);
            if let Ok(h) = Hub::of(&k) {
                h.sweep(&k, minutes.max(1) * MINUTE).await;
            }
        }
    });
}

pub fn load(k: &Kernel, ws: &str, id: &str) -> Result<crate::model::Tab> {
    let mut t = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT * FROM browser_tabs WHERE id=? AND workspace_id=?",
                params![id, ws],
                load_tab,
            )
            .optional()?)
        })?
        .ok_or_else(|| Error::not_found("tab", id))?;
    if let Ok(h) = Hub::of(k)
        && let Some(l) = h.live(id)
    {
        t.live = true;
        if !t.private_entry() {
            t.dialog = l.public_dialog();
        }
    }
    if t.reason.as_deref() == Some(crate::checkout::REASON) && t.state != crate::model::TabState::Closed {
        let live = Hub::of(k).ok().and_then(|h| h.live(id));
        t.checkout = Some(crate::checkout::info(live.as_deref()));
    }
    Ok(t)
}

/// Keep the tab's address and title, and tell screens when they change.
fn remember(k: &Kernel, ws: &str, tab: &str, url: &str, title: &str) -> Result<()> {
    k.db().write(|tx| {
        let n = tx.execute(
            "UPDATE browser_tabs SET url=?1, title=?2, updated_at=?3 WHERE id=?4 AND (url!=?1 OR title!=?2)
             AND (state='agent' OR (state='person' AND reason IS NULL))",
            params![url, title, tx.now, tab],
        )?;
        if n > 0 {
            tx.emit(NewEvent::new(ws, "browser_tabs", "updated", tab, json!({"url": url, "title": title})))?;
        }
        Ok(())
    })
}

/// Read the address and title from the browser after a page settles. The change event can arrive
/// before a new tab is known here, and then nothing else would bring the title in.
pub async fn refresh(k: &Kernel, ws: &str, t: &LiveTab) {
    if !t.protected()
        && !crate::checkout::tracking(t)
        && let Ok((url, title)) = crate::page::location(t).await
        && !t.protected()
        && !crate::checkout::tracking(t)
    {
        let _ = remember(k, ws, &t.id, &url, &title);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod profile_reset_tests;

#[cfg(test)]
mod view_tests;

#[cfg(test)]
mod location_tests;

#[cfg(test)]
mod snapshot_tests;
