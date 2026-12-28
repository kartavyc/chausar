//! Temporary browsing is outside Hub by design. Hub owns durable tabs, page
//! history, recordings, downloads, approvals and broadcast signals. A private
//! tab must never take any of those paths, even for its first navigation.
mod folder;
pub(super) mod page;

use crate::chrome::{self, Chrome, Launch};
use chausar_kernel::base::{WorkspaceState, workspace};
use chausar_kernel::{Code, Ctx, DONE, Effect, Error, Kernel, Op, Result, Setup};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrivateOpen {
    url: String,
    /// Only its fixed network route is used. Never open that profile.
    profile: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrivateTab {
    tab: String,
}

#[derive(Serialize, JsonSchema)]
struct PrivateFrame {
    url: String,
    document: String,
    width: u32,
    height: u32,
    data: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum PrivateAction {
    Navigate { url: String },
    Back,
    Forward,
    Reload,
    Input { document: String, event: Value },
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrivateControl {
    tab: String,
    action: PrivateAction,
}

fn unavailable() -> Error {
    Error::unavailable("The private tab is unavailable. Close it and open a new private tab.")
}

pub(super) fn available(c: &Ctx) -> bool {
    cfg!(unix) && check(c).is_ok()
}

pub(super) fn stop(c: &Ctx) {
    if c.is_host_owner()
        && let Some(tabs) = c.k.ext::<Sessions>()
    {
        let mut map = tabs.tabs();
        tabs.stops.fetch_add(1, Ordering::SeqCst);
        map.clear();
    }
}

fn check(c: &Ctx) -> Result<&str> {
    // Use only Chrome's private pipe transport, not a localhost debug port.
    if !cfg!(unix) {
        return Err(unavailable());
    }
    if !c.is_host_owner() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on the computer hosting Chausar can use private tabs.",
        ));
    }
    let ws = c.workspace()?;
    if c.k.stopping().is_cancelled() || c.read(|db| workspace(db, ws))?.state != WorkspaceState::Active {
        return Err(unavailable());
    }
    Ok(ws)
}

fn route(c: &Ctx, profile: Option<&str>) -> Result<Option<String>> {
    let ws = check(c)?;
    let Some(id) = profile else { return Ok(None) };
    c.read(|db| {
        db.query_row(
            "SELECT network_proxy FROM browser_profiles WHERE workspace_id=? AND id=? AND kind!='system'",
            params![ws, id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(unavailable)
    })
}

struct Entry {
    ws: String,
    profile: Option<String>,
    page: page::Page,
    // Drop Chrome before removing the directory, even if the viewer left.
    chrome: Chrome,
    _folder: folder::Folder,
    _permit: OwnedSemaphorePermit,
    viewed: Instant,
    acted: Instant,
}
impl Entry {
    fn live(&self) -> bool {
        self.viewed.elapsed() < Duration::from_secs(45)
            && self.acted.elapsed() < Duration::from_secs(15 * 60)
            && !self.chrome.cdp.closed()
    }
}

#[derive(Default)]
struct Sessions {
    entries: Mutex<HashMap<String, Entry>>,
    stops: AtomicU64,
}
impl Sessions {
    fn tabs(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn page(&self, c: &Ctx, id: &str, action: bool) -> Result<page::Page> {
        let ws = check(c)?;
        let mut tabs = self.tabs();
        let entry =
            tabs.get_mut(id).filter(|entry| entry.ws == ws && entry.live()).ok_or_else(unavailable)?;
        entry.viewed = Instant::now();
        if action {
            entry.acted = entry.viewed;
        }
        Ok(entry.page.clone())
    }
}
fn sessions(k: &Kernel) -> Result<Arc<Sessions>> {
    k.ext::<Sessions>().ok_or_else(unavailable)
}

pub(super) fn contact_page(c: &Ctx, tab: &str, profile: &str) -> Result<page::Page> {
    check(c)?;
    with_contact_tab(c, tab, profile, |page| Ok(page.clone()))
}

pub(super) fn with_contact_tab<T>(
    c: &Ctx,
    tab: &str,
    profile: &str,
    use_page: impl FnOnce(&page::Page) -> Result<T>,
) -> Result<T> {
    if !c.is_host_owner() {
        return Err(unavailable());
    }
    let ws = c.workspace()?;
    let tabs = sessions(&c.k)?;
    let entries = tabs.tabs();
    let entry = entries
        .get(tab)
        .filter(|entry| entry.ws == ws && entry.profile.as_deref() == Some(profile) && entry.live())
        .ok_or_else(unavailable)?;
    use_page(&entry.page)
}

async fn open(c: Ctx, i: PrivateOpen, limit: Arc<Semaphore>) -> Result<PrivateTab> {
    let proxy = route(&c, i.profile.as_deref())?;
    let ws = check(&c)?.to_owned();
    let url = page::address(&i.url)?;
    let sessions = sessions(&c.k)?;
    let generation = sessions.stops.load(Ordering::SeqCst);
    let permit = limit
        .try_acquire_owned()
        .map_err(|_| Error::conflict("Close a private tab before opening another."))?;
    let exe = chrome::find().ok_or_else(|| {
        Error::missing("chrome", "Chausar needs Google Chrome or Chromium on this computer to browse.")
    })?;
    let folder = folder::Folder::new(c.k.home())?;
    let dir = folder.path.join("profile");
    let chrome = chrome::launch_with_network(
        Launch { exe: &exe, profile_dir: &dir, headless: true, width: 1160, height: 720 },
        proxy.as_deref(),
        crate::language::chosen(&c.k)?,
    )
    .await?;
    if route(&c, i.profile.as_deref())? != proxy || generation != sessions.stops.load(Ordering::SeqCst) {
        return Err(unavailable());
    }
    let page = page::Page::start(&chrome).await.map_err(|_| unavailable())?;
    if generation != sessions.stops.load(Ordering::SeqCst) || c.k.stopping().is_cancelled() {
        return Err(unavailable());
    }
    page.navigate(&url).await?;
    let tab = uuid::Uuid::new_v4().simple().to_string();
    let mut tabs = sessions.tabs();
    if generation != sessions.stops.load(Ordering::SeqCst) || c.k.stopping().is_cancelled() {
        return Err(unavailable());
    }
    tabs.insert(
        tab.clone(),
        Entry {
            ws,
            profile: i.profile,
            page,
            chrome,
            _folder: folder,
            _permit: permit,
            viewed: Instant::now(),
            acted: Instant::now(),
        },
    );
    Ok(PrivateTab { tab })
}

pub(super) fn register(s: &mut Setup) {
    let limit = Arc::new(Semaphore::new(3));
    s.provide(Arc::new(Sessions::default()));
    s.ops.add(
        Op::new(Effect::Act, "browser.private_open", "Open a private tab").ui_only().timeout(60),
        move |c: Ctx, i: PrivateOpen| open(c, i, limit.clone()),
    );
    s.ops.add(
        Op::read("browser.private_frame", "View a private tab").ui_only(),
        |c: Ctx, i: PrivateTab| async move {
            let tabs = sessions(&c.k)?;
            let frame = tabs.page(&c, &i.tab, false)?.frame().await?;
            tabs.page(&c, &i.tab, false)?;
            Ok(frame)
        },
    );
    s.ops.add(
        Op::new(Effect::Act, "browser.private_act", "Use a private tab").ui_only(),
        |c: Ctx, i: PrivateControl| async move {
            sessions(&c.k)?.page(&c, &i.tab, true)?.act(i.action).await?;
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::write("browser.private_close", "Close a private tab").ui_only(),
        |c: Ctx, i: PrivateTab| async move {
            let ws = check(&c)?;
            let tabs = sessions(&c.k)?;
            let mut map = tabs.tabs();
            if map.get(&i.tab).is_none_or(|entry| entry.ws != ws) {
                return Err(unavailable());
            }
            map.remove(&i.tab);
            Ok(DONE)
        },
    );
}

pub(super) fn start(k: &Kernel) -> Result<()> {
    folder::cleanup(k.home());
    let pool = sessions(k)?;
    let stop = k.stopping();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stop.cancelled()=>{pool.tabs().clear();break;}
                _ = tokio::time::sleep(Duration::from_secs(5))=>pool.tabs().retain(|_,entry|entry.live()),
            }
        }
    });
    Ok(())
}
