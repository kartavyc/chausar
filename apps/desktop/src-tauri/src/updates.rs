//! Desktop releases use only the feed and public key compiled into the signed app.
//! The renderer never gets an updater handle or chooses a URL, package or signing key.
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(desktop)]
use std::sync::Mutex;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, State, Url};

mod automatic;
#[cfg(desktop)]
mod background;
#[cfg(desktop)]
mod installation;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Status,
    AutomaticChecks,
    Check,
    Download,
    Discard,
    Install,
}

#[derive(Debug, Serialize)]
pub struct Status {
    current: String,
    enabled: bool,
    #[cfg(desktop)]
    external: Option<installation::External>,
    available: Option<String>,
    offer: Option<u64>,
    prepared: Option<u64>,
    restart_later: bool,
    automatic_checks: Option<automatic::Consent>,
    downloading: bool,
    launch_failed: bool,
}

#[cfg(desktop)]
#[derive(Debug)]
struct Offer {
    id: u64,
    version: String,
    signature: String,
}

#[cfg(desktop)]
enum Pending {
    Offered(Offer),
    Downloaded(Box<Download>),
}

#[cfg(desktop)]
struct Download {
    id: u64,
    package: tauri_plugin_updater::Update,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Updates {
    #[cfg(desktop)]
    pending: Mutex<Option<Pending>>,
    #[cfg(desktop)]
    sequence: std::sync::atomic::AtomicU64,
    #[cfg(desktop)]
    installed: AtomicBool,
    #[cfg(desktop)]
    busy: AtomicBool,
    #[cfg(desktop)]
    checked: AtomicBool,
    #[cfg(desktop)]
    downloading: AtomicBool,
    #[cfg(desktop)]
    launch_failed: AtomicBool,
    #[cfg(desktop)]
    stop_download: tokio::sync::Notify,
}

#[cfg(desktop)]
struct Checking<'a>(&'a AtomicBool);
#[cfg(desktop)]
impl Drop for Checking<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(desktop)]
impl Updates {
    fn external_status(
        &self,
        current: String,
        reason: installation::External,
    ) -> Result<Status, &'static str> {
        self.stop_download.notify_waiters();
        *self.pending.lock().map_err(|_| "busy")? = None;
        Ok(Status {
            current,
            enabled: false,
            external: Some(reason),
            available: None,
            offer: None,
            prepared: None,
            restart_later: false,
            automatic_checks: None,
            downloading: false,
            launch_failed: false,
        })
    }

    fn begin(&self) -> Result<Checking<'_>, &'static str> {
        self.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).map_err(|_| "busy")?;
        Ok(Checking(&self.busy))
    }

    fn next_id(&self) -> u64 {
        self.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn remember(&self, package: tauri_plugin_updater::Update) -> Result<(), &'static str> {
        *self.pending.lock().map_err(|_| "busy")? = Some(Pending::Offered(Offer {
            id: self.next_id(),
            version: package.version,
            signature: package.signature,
        }));
        Ok(())
    }

    fn stage(&self, package: tauri_plugin_updater::Update, bytes: Vec<u8>) -> Result<(), &'static str> {
        let id = self.next_id();
        *self.pending.lock().map_err(|_| "busy")? =
            Some(Pending::Downloaded(Box::new(Download { id, package, bytes })));
        Ok(())
    }

    fn take_offer(&self, id: Option<u64>, version: Option<&str>) -> Result<Offer, &'static str> {
        let mut pending = self.pending.lock().map_err(|_| "busy")?;
        if !matches!(pending.as_ref(), Some(Pending::Offered(offer)) if same_release(offer.id, &offer.version, id, version))
        {
            return Err("changed");
        }
        let Some(Pending::Offered(offer)) = pending.take() else { return Err("changed") };
        Ok(offer)
    }
}

fn safe_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.host_str().is_some_and(|v| {
            let host = v.trim_end_matches('.');
            host.contains('.')
                && host.parse::<std::net::IpAddr>().is_err()
                && ![".invalid", ".local", ".localhost", ".example", ".test"]
                    .iter()
                    .any(|s| host.ends_with(s))
                && !["example.com", "example.org", "example.net"]
                    .iter()
                    .any(|s| host == *s || host.ends_with(&format!(".{s}")))
        })
}

pub fn configured(data: Option<&Value>) -> bool {
    let Some(config) = data else { return false };
    let Some(keys) = config.as_object() else { return false };
    // Reject even alternative spellings of dangerous transport options.
    if !keys.keys().all(|k| matches!(k.as_str(), "pubkey" | "endpoints" | "windows" | "requireSignedVersion"))
    {
        return false;
    }
    config["requireSignedVersion"] == true
        && config["pubkey"].as_str().is_some_and(|s| !s.trim().is_empty())
        && config["endpoints"].as_array().is_some_and(|feeds| {
            feeds.len() == 1
                && feeds[0]
                    .as_str()
                    .and_then(|s| Url::parse(s).ok())
                    .is_some_and(|url| safe_url(&url) && url.query().is_none())
        })
}

#[cfg(desktop)]
fn idle(health: &Value, computer: &Value) -> Result<(), &'static str> {
    if health["database"] != "ok" || !health["jobs"].is_object() {
        return Err("unknown");
    }
    let active = computer["active"].as_array().ok_or("unknown")?;
    if !active.is_empty() {
        return Err("control");
    }
    if health["restart"]["signing_in"].as_bool().ok_or("unknown")? {
        return Err("signin");
    }
    if health["restart"]["sending"].as_bool().ok_or("unknown")? {
        return Err("sending");
    }
    if let Some(n) = health["jobs"].get("running")
        && n.as_u64().ok_or("unknown")? > 0
    {
        return Err("working");
    }
    Ok(())
}

#[cfg(desktop)]
fn only_window(app: &AppHandle, window: &tauri::WebviewWindow) -> Result<(), &'static str> {
    use tauri::Manager;
    let windows = app.webview_windows();
    if windows.len() != 1 || !windows.contains_key(window.label()) || !window.is_visible().unwrap_or(false) {
        return Err("windows");
    }
    Ok(())
}

#[cfg(desktop)]
async fn check_activity(app: &AppHandle, window: &tauri::WebviewWindow) -> Result<(), &'static str> {
    use tauri::Manager;
    only_window(app, window)?;
    let engine = app.state::<std::sync::Arc<crate::Engine>>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let health = engine.call("system.health", serde_json::json!({})).ok_or("unknown")?;
        let computer = engine.call("computer.sessions", serde_json::json!({})).ok_or("unknown")?;
        idle(&health, &computer)
    })
    .await
    .map_err(|_| "unknown")??;
    only_window(app, window)
}

#[cfg(desktop)]
fn same_release(expected: u64, name: &str, id: Option<u64>, version: Option<&str>) -> bool {
    id == Some(expected) && version == Some(name)
}

#[cfg(any(target_os = "macos", windows))]
pub fn enabled(app: &AppHandle) -> bool {
    installation::channel(app).is_ok()
}

#[cfg(desktop)]
fn signed_config(app: &AppHandle) -> Result<&Value, &'static str> {
    installation::channel(app).map_err(|_| "disabled")
}

#[cfg(desktop)]
fn changed(app: &AppHandle) {
    use tauri::Emitter;
    // Windows read a fresh snapshot. Never broadcast feed URLs or signatures.
    let _ = app.emit("desktop-updates-changed", ());
}

#[cfg(desktop)]
async fn release(
    app: &AppHandle,
    timeout: std::time::Duration,
) -> Result<Option<tauri_plugin_updater::Update>, &'static str> {
    use tauri_plugin_updater::UpdaterExt;
    let client = app
        .updater_builder()
        .timeout(timeout)
        .configure_client(|client| {
            client.https_only(true).connect_timeout(std::time::Duration::from_secs(10))
        })
        .build()
        .map_err(|_| "disabled")?;
    let found = client.check().await.map_err(|_| "check")?;
    if found.as_ref().is_some_and(|p| !safe_url(&p.download_url) || p.signature.trim().is_empty()) {
        return Err("invalid");
    }
    Ok(found)
}

/// One delayed attempt per launch, with a persisted cooldown shared by successive launches.
#[cfg(desktop)]
pub fn start(app: &AppHandle) {
    let Ok(config) = signed_config(app) else { return };
    let Ok(local) = automatic::Local::open(app, config) else { return };
    let consent = local.consent();
    if !consent.on {
        return;
    }
    drop(local);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(automatic::START_DELAY).await;
        use tauri::Manager;
        if app.state::<std::sync::Arc<crate::Engine>>().connection().is_some() {
            let _ = launch_check(&app, consent.revision).await;
        }
    });
}

#[cfg(desktop)]
async fn launch_check(app: &AppHandle, revision: u64) -> Result<(), &'static str> {
    use tauri::Manager;
    let config = signed_config(app)?;
    let updates = app.state::<Updates>();
    let guard = updates.begin()?;
    if updates.checked.load(Ordering::Relaxed)
        || updates.installed.load(Ordering::Acquire)
        || updates.pending.lock().map_err(|_| "busy")?.is_some()
    {
        return Ok(());
    }
    if !automatic::Local::open(app, config)?.reserve(revision)? {
        return Ok(());
    }
    updates.checked.store(true, Ordering::Relaxed);
    let package = match release(app, std::time::Duration::from_secs(20)).await {
        Ok(Some(package)) => package,
        Ok(None) => return Ok(()),
        Err(error) => {
            if automatic::Local::open(app, config)?.allows(revision) {
                updates.launch_failed.store(true, Ordering::Release);
                drop(guard);
                changed(app);
            }
            return Err(error);
        }
    };
    // Subscribe before checking the revision so a change between reading the
    // preference and the first network poll cancels the request as well.
    let stop = updates.stop_download.notified();
    let consent = automatic::Local::open(app, config)?.consent();
    if !consent.on || consent.revision != revision {
        return Ok(());
    }
    let bytes = if consent.download {
        signed_config(app)?;
        updates.downloading.store(true, Ordering::Release);
        let active = Checking(&updates.downloading);
        changed(app);
        let bytes = background::download(&package, stop).await;
        drop(active);
        bytes
    } else {
        None
    };
    let result: Result<(), &'static str> = (|| {
        signed_config(app)?;
        let consent = automatic::Local::open(app, config)?;
        if !consent.allows(revision) {
            return Ok(());
        }
        if let Some(bytes) = bytes {
            updates.stage(package, bytes)?;
        } else {
            // A missing length, oversized build or unavailable transfer leaves
            // the same manual review path. Installation still requires a click.
            updates.remember(package)?;
        }
        Ok(())
    })();
    drop(guard);
    changed(app);
    result
}

#[cfg(desktop)]
fn status(app: &AppHandle, updates: &Updates) -> Result<Status, &'static str> {
    let config = match installation::channel(app) {
        Ok(config) => config,
        Err(reason) => return updates.external_status(app.package_info().version.to_string(), reason),
    };
    let automatic_checks = automatic::Local::open(app, config).ok().map(|p| p.consent());
    let pending = updates.pending.lock().map_err(|_| "busy")?;
    let (available, offer, prepared) = match pending.as_ref() {
        Some(Pending::Offered(o)) => (Some(o.version.clone()), Some(o.id), None),
        Some(Pending::Downloaded(f)) => (Some(f.package.version.clone()), None, Some(f.id)),
        None => (None, None, None),
    };
    Ok(Status {
        current: app.package_info().version.to_string(),
        enabled: true,
        external: None,
        available,
        offer,
        prepared,
        restart_later: updates.installed.load(Ordering::Acquire),
        automatic_checks,
        downloading: updates.downloading.load(Ordering::Acquire),
        launch_failed: updates.launch_failed.load(Ordering::Acquire),
    })
}

#[tauri::command]
pub async fn desktop_update(
    window: tauri::WebviewWindow,
    updates: State<'_, Updates>,
    action: Action,
    version: Option<String>,
    offer: Option<u64>,
    prepared: Option<u64>,
    consent: Option<automatic::Change>,
) -> Result<Status, &'static str> {
    use tauri::Manager;
    let app = window.app_handle();
    #[cfg(desktop)]
    {
        if action == Action::Status {
            return status(app, &updates);
        }
        let config = signed_config(app)?;
        if action == Action::AutomaticChecks {
            if !window.is_visible().unwrap_or(false) || !window.is_focused().unwrap_or(false) {
                return Err("settings");
            }
            let local = automatic::Local::open(app, config)?;
            let previous = local.consent();
            let current = local.change(consent.ok_or("settings")?)?;
            if previous.revision != current {
                updates.stop_download.notify_waiters();
                updates.launch_failed.store(false, Ordering::Release);
            }
            changed(app);
            return status(app, &updates);
        }
        let guard = updates.begin()?;
        let result = manual(app, &window, &updates, action, version.as_deref(), offer, prepared).await;
        let result = result.and_then(|restarting| {
            let mut snapshot = status(app, &updates)?;
            if restarting {
                snapshot.restart_later = false;
            }
            Ok(snapshot)
        });
        drop(guard);
        changed(app);
        result
    }
    #[cfg(not(desktop))]
    {
        if action != Action::Status {
            return Err("disabled");
        }
        Ok(Status {
            current: app.package_info().version.to_string(),
            enabled: false,
            available: None,
            offer: None,
            prepared: None,
            restart_later: false,
            automatic_checks: None,
            downloading: false,
            launch_failed: false,
        })
    }
}

#[cfg(desktop)]
async fn manual(
    app: &AppHandle,
    window: &tauri::WebviewWindow,
    updates: &Updates,
    action: Action,
    version: Option<&str>,
    offer: Option<u64>,
    prepared: Option<u64>,
) -> Result<bool, &'static str> {
    if updates.installed.load(Ordering::Acquire) {
        return Ok(false);
    }
    if matches!(action, Action::Install | Action::Discard) {
        // Keep the download on a busy result, and never accept a previous download's ID.
        if !matches!(updates.pending.lock().map_err(|_| "busy")?.as_ref(),
            Some(Pending::Downloaded(file)) if same_release(file.id, &file.package.version, prepared, version))
        {
            return Err("changed");
        }
        if action == Action::Install {
            check_activity(app, window).await?;
            signed_config(app)?;
        }
        let Some(Pending::Downloaded(file)) = updates.pending.lock().map_err(|_| "busy")?.take() else {
            return Err("changed");
        };
        if action == Action::Discard {
            return Ok(false);
        }
        // The updater verifies the bytes again at installation. Windows may exit
        // here. Elsewhere a late change in activity defers restart to the user.
        tauri::async_runtime::spawn_blocking(move || file.package.install(file.bytes))
            .await
            .map_err(|_| "install")?
            .map_err(|_| "install")?;
        updates.installed.store(true, Ordering::Release);
        let restarting = check_activity(app, window).await.is_ok();
        if restarting {
            app.request_restart();
        }
        return Ok(restarting);
    }

    let timeout = std::time::Duration::from_secs(180);
    if action == Action::Check {
        {
            let mut pending = updates.pending.lock().map_err(|_| "busy")?;
            if matches!(pending.as_ref(), Some(Pending::Downloaded(_))) {
                return Err("busy");
            }
            *pending = None;
        }
        updates.checked.store(true, Ordering::Relaxed);
        updates.launch_failed.store(false, Ordering::Release);
        if let Some(package) = release(app, timeout).await? {
            updates.remember(package)?;
        }
        return Ok(false);
    }

    // Resolve the exact offer before contacting the feed, then compare the release
    // again. An older window cannot consume a newer offer for the same version.
    let reviewed = updates.take_offer(offer, version)?;
    let package = release(app, timeout).await?.ok_or("changed")?;
    if reviewed.version != package.version || reviewed.signature != package.signature {
        return Err("changed");
    }
    signed_config(app)?;
    let bytes = package.download(|_, _| {}, || {}).await.map_err(|_| "download")?;
    signed_config(app)?;
    updates.stage(package, bytes)?;
    Ok(false)
}

#[cfg(all(test, desktop))]
mod tests;
