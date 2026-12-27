//! Desktop releases use only the feed and public key compiled into the signed app.
//! The renderer never gets an updater handle or chooses a URL, package or signing key.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, State, Url};

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Status,
    Check,
    Download,
    Discard,
    Install,
}

#[derive(Debug, Serialize)]
pub struct Status {
    current: String,
    enabled: bool,
    available: Option<String>,
    prepared: Option<u64>,
    restart_later: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Offer {
    version: String,
    signature: String,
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
    downloaded: Mutex<Option<Download>>,
    #[cfg(desktop)]
    sequence: std::sync::atomic::AtomicU64,
    installed: AtomicBool,
    busy: AtomicBool,
    offer: Mutex<Option<Offer>>,
}

struct Checking<'a>(&'a AtomicBool);
impl Drop for Checking<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Updates {
    fn begin(&self) -> Result<Checking<'_>, &'static str> {
        self.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).map_err(|_| "busy")?;
        Ok(Checking(&self.busy))
    }

    fn remember(&self, offer: Option<Offer>) {
        *self.offer.lock().unwrap_or_else(|e| e.into_inner()) = offer;
    }

    /// Re-read the feed after confirmation. Installation is permitted only for the same
    /// signed release this process just offered. Another window may have checked since.
    fn matches(&self, version: Option<&str>, checked: &Offer) -> bool {
        let offer = self.offer.lock().unwrap_or_else(|e| e.into_inner()).take();
        version == Some(checked.version.as_str()) && offer.as_ref() == Some(checked)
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
        && config["pubkey"].as_str().is_some_and(|s| !s.is_empty())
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
fn same_download(expected: u64, name: &str, id: Option<u64>, version: Option<&str>) -> bool {
    id == Some(expected) && version == Some(name)
}

#[tauri::command]
pub async fn desktop_update(
    app: AppHandle,
    window: tauri::WebviewWindow,
    prepared: Option<u64>,
    updates: State<'_, Updates>,
    action: Action,
    version: Option<String>,
) -> Result<Status, &'static str> {
    let mut status = Status {
        current: app.package_info().version.to_string(),
        enabled: cfg!(desktop) && configured(app.config().plugins.0.get("updater")),
        available: None,
        prepared: None,
        restart_later: updates.installed.load(Ordering::Acquire),
    };
    #[cfg(desktop)]
    if let Some(file) = updates.downloaded.lock().map_err(|_| "busy")?.as_ref() {
        status.available = Some(file.package.version.clone());
        status.prepared = Some(file.id);
    }
    if action == Action::Status {
        return Ok(status);
    }
    if !status.enabled {
        return Err("disabled");
    }
    #[cfg(desktop)]
    {
        use std::time::Duration;
        use tauri_plugin_updater::UpdaterExt;
        let _guard = updates.begin()?;
        if updates.installed.load(Ordering::Acquire) {
            status.restart_later = true;
            return Ok(status);
        }
        if matches!(action, Action::Install | Action::Discard) {
            // A stale window cannot install or discard a newer download, even if both
            // downloads have the same version number. Keep the file on a busy result.
            {
                let held = updates.downloaded.lock().map_err(|_| "busy")?;
                let file = held.as_ref().ok_or("changed")?;
                if !same_download(file.id, &file.package.version, prepared, version.as_deref()) {
                    return Err("changed");
                }
            }
            if action == Action::Install {
                check_activity(&app, &window).await?;
            }
            let file = updates.downloaded.lock().map_err(|_| "busy")?.take().ok_or("changed")?;
            status.available = None;
            status.prepared = None;
            if action == Action::Discard {
                return Ok(status);
            }
            // The updater verifies the bytes again at installation. Windows may exit
            // here. Elsewhere a late change in activity defers restart to the user.
            tauri::async_runtime::spawn_blocking(move || file.package.install(file.bytes))
                .await
                .map_err(|_| "install")?
                .map_err(|_| "install")?;
            updates.installed.store(true, Ordering::Release);
            if check_activity(&app, &window).await.is_ok() {
                app.request_restart();
            } else {
                status.restart_later = true;
            }
            return Ok(status);
        }
        if updates.downloaded.lock().map_err(|_| "busy")?.is_some() {
            return Err("busy");
        }
        if action == Action::Check {
            updates.remember(None);
        }
        let client = app
            .updater_builder()
            .timeout(Duration::from_secs(180))
            .configure_client(|client| client.https_only(true).connect_timeout(Duration::from_secs(10)))
            .build()
            .map_err(|_| "disabled")?;
        let found = client.check().await.map_err(|_| "check")?;
        let Some(package) = found else {
            updates.remember(None);
            if action == Action::Download {
                return Err("changed");
            }
            return Ok(status);
        };
        if !safe_url(&package.download_url) || package.signature.trim().is_empty() {
            updates.remember(None);
            return Err("invalid");
        }
        let offer = Offer { version: package.version.clone(), signature: package.signature.clone() };
        if action == Action::Check {
            status.available = Some(offer.version.clone());
            updates.remember(Some(offer));
            return Ok(status);
        }
        if !updates.matches(version.as_deref(), &offer) {
            return Err("changed");
        }
        // Never restart from a network callback. Confirm only after a verified
        // download, so the user can finish anything started while it was running.
        let bytes = package.download(|_, _| {}, || {}).await.map_err(|_| "install")?;
        let id = updates.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        status.available = Some(package.version.clone());
        status.prepared = Some(id);
        *updates.downloaded.lock().map_err(|_| "busy")? = Some(Download { id, package, bytes });
        Ok(status)
    }
    #[cfg(not(desktop))]
    Err("disabled")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_live_work_blocks_a_restart_and_unknown_states_fail_closed() {
        let h = json!({"jobs":{"queued":9,"waiting":2},"pending_approvals":7,"database":"ok","restart":{"sending":false,"signing_in":false}});
        let device = json!({"active":[]});
        assert_eq!(idle(&h, &device), Ok(()));
        for (path, value, result) in [
            ("/jobs/running", json!(1), "working"),
            ("/jobs/running", json!("zero"), "unknown"),
            ("/restart/sending", json!(true), "sending"),
            ("/restart/signing_in", json!(true), "signin"),
            ("/restart", json!(null), "unknown"),
            ("/database", json!("broken"), "unknown"),
        ] {
            let mut changed = h.clone();
            changed["jobs"]["running"] = json!(0);
            *changed.pointer_mut(path).unwrap() = value;
            assert_eq!(idle(&changed, &device), Err(result));
        }
        for state in ["person", "agent"] {
            assert_eq!(idle(&h, &json!({"active":[{"state":state}]})), Err("control"));
        }
        assert_eq!(idle(&h, &Value::Null), Err("unknown"));
        assert!(same_download(2, "1.0", Some(2), Some("1.0")));
        assert!(!same_download(2, "1.0", Some(1), Some("1.0")));
        assert!(!same_download(2, "1.0", Some(2), Some("2.0")));
        assert!(!same_download(2, "1.0", None, None));
    }

    #[test]
    fn only_a_secure_release_feed_can_enable_updates() {
        assert!(!configured(None));
        let mut release = json!({"requireSignedVersion":true,"pubkey":"fixture","endpoints":["https://releases.service.dev/latest.json"]});
        assert!(configured(Some(&release)));
        for endpoint in [
            "http://releases.service.dev",
            "https://updates.example.org",
            "https://127.0.0.1",
            "https://user@host.dev",
            "https://host.dev/a?token=oops",
        ] {
            release["endpoints"][0] = json!(endpoint);
            assert!(!configured(Some(&release)));
        }
        release["endpoints"][0] = json!("https://releases.service.dev/latest.json");
        release["requireSignedVersion"] = json!(false);
        assert!(!configured(Some(&release)));
        release["requireSignedVersion"] = json!(true);
        release["allowDowngrades"] = json!(true);
        assert!(!configured(Some(&release)));
    }

    #[test]
    fn a_check_allows_only_one_install_of_the_reviewed_signature() {
        let updates = Updates::default();
        let package = |signature: &str| Offer { version: "1.2.3".into(), signature: signature.into() };
        assert!(!updates.matches(Some("1.2.3"), &package("one")));
        updates.remember(Some(package("one")));
        assert!(!updates.matches(Some("1.2.3"), &package("two")));
        updates.remember(Some(package("one")));
        assert!(!updates.matches(Some("1.2.4"), &package("one")));
        updates.remember(Some(package("one")));
        assert!(updates.matches(Some("1.2.3"), &package("one")));
        assert!(!updates.matches(Some("1.2.3"), &package("one")));
        let lock = updates.begin().unwrap();
        assert!(updates.begin().is_err());
        drop(lock);
        assert!(updates.begin().is_ok());
    }
}
