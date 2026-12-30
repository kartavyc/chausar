//! The local registry is the authority for individual installed copies. Only the
//! native window label selects a grant; the page has no credential or command bridge.
mod launch;
mod launcher;
mod questions;
mod registry;
mod upgrade;
mod window;

use crate::engine::{Conn, Engine};
use crate::startup::{Milestone, Startup};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, http};

pub use launch::{open, open_link};
use launcher::Platform;
pub use launcher::{launched, valid_id};
use registry::{Grant, LauncherAccess, Registry};

const UNAVAILABLE: &str = "unavailable";
const FAILED: &str = "failed";
const SCHEME: &str = "chausar-page";
pub(crate) const LOCATION: &str = "chausar-page://localhost/index.html";

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    id: String,
    page: String,
    version: u32,
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ability {
    Ask,
    Notify,
}

// Worker threads serialize grant writes and requests. The window map is only
// locked briefly so creating or closing a window never waits for the engine.
static ACCESS: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub struct Windows(Mutex<BTreeMap<String, Arc<Mutex<Session>>>>);

#[derive(Default)]
struct Session {
    origin: Option<String>,
    deferred: BTreeSet<Ability>,
    shown: Option<Value>,
}

impl Session {
    fn accepts(&self, address: &str) -> bool {
        self.origin.as_ref().is_none_or(|origin| {
            local_url(address).is_ok_and(|url| url.origin().ascii_serialization() == *origin)
        })
    }

    fn state(&self, approved: &BTreeSet<Ability>, ability: Ability) -> &'static str {
        if approved.contains(&ability) {
            "allowed"
        } else if self.deferred.contains(&ability) {
            "deferred"
        } else {
            "undecided"
        }
    }
}

pub(crate) fn selector(label: &str) -> Option<&str> {
    label.strip_prefix("page-app-").filter(|id| valid_id(id))
}

pub(crate) fn label(id: &str) -> String {
    format!("page-app-{id}")
}

pub(crate) fn shell_url(url: &Url) -> bool {
    let origin = if cfg!(windows) {
        url.scheme() == "http" && url.host_str() == Some("chausar-page.localhost")
    } else {
        url.scheme() == SCHEME && url.host_str() == Some("localhost")
    };
    origin
        && url.path() == "/index.html"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

pub fn window_command(window: &tauri::Webview, command: &str) -> bool {
    command == "desktop_page_window"
        && selector(window.label()).is_some()
        && window.url().is_ok_and(|u| shell_url(&u))
}

pub fn protocol(
    ctx: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: http::Request<Vec<u8>>,
) -> http::Response<&'static [u8]> {
    let asset: Option<(&str, &[u8])> = if selector(ctx.webview_label()).is_some()
        && request.method() == http::Method::GET
        && request.uri().query().is_none()
    {
        match request.uri().path() {
            "/index.html" => Some(("text/html; charset=utf-8", include_bytes!("page_apps/window.html"))),
            "/window.js" => Some(("text/javascript; charset=utf-8", include_bytes!("page_apps/window.js"))),
            "/window.css" => Some(("text/css; charset=utf-8", include_bytes!("page_apps/window.css"))),
            _ => None,
        }
    } else {
        None
    };
    let response = http::Response::builder()
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer");
    match asset {
        Some((mime, body)) => response
            .header("Content-Type", mime)
            .header(
                "Content-Security-Policy",
                concat!(
                    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; ",
                    "connect-src ipc: http://ipc.localhost; frame-src 'self' about:; ",
                    "base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
                ),
            )
            .body(body)
            .unwrap(),
        None => response.status(404).body(&[][..]).unwrap(),
    }
}

fn create(app: &AppHandle, id: &str) {
    let label = label(id);
    let url = Url::parse(LOCATION).expect("fixed page window URL");
    let window = crate::webview(app, &label, WebviewUrl::CustomProtocol(url))
        .title("Chausar")
        .inner_size(960.0, 700.0)
        .min_inner_size(360.0, 380.0)
        .incognito(true)
        .on_page_load(|window, page| {
            if page.event() == tauri::webview::PageLoadEvent::Finished {
                window
                    .state::<Startup>()
                    .record(Milestone::Navigation { label: window.label(), local: shell_url(page.url()) });
            }
        })
        .on_navigation(|url| shell_url(url) || url.as_str() == "about:srcdoc")
        .on_permission_request(|_, _| tauri::webview::PermissionResponse::Deny)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .build();
    if window.is_err()
        && let Ok(mut sessions) = app.state::<Windows>().0.lock()
    {
        sessions.remove(id);
    }
}

fn installed_platform() -> Option<Platform> {
    if cfg!(debug_assertions) { None } else { Platform::here() }
}

fn registry(engine: &Engine) -> Registry {
    Registry(engine.home.join("desktop-pages"))
}

fn local_url(address: &str) -> Result<Url, &'static str> {
    let url = Url::parse(address).map_err(|_| UNAVAILABLE)?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(UNAVAILABLE);
    }
    Ok(url)
}

/// Use only this attachment to the local engine. No redirect or proxy can take its credential.
fn call(engine: &Engine, conn: &Arc<Conn>, ws: &str, op: &str, input: Value) -> Result<Value, &'static str> {
    let url = local_url(&conn.url)?;
    engine.while_connected(conn, || ()).ok_or(UNAVAILABLE)?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .max_redirects(0)
        .proxy(None)
        .build()
        .new_agent();
    let address = url.join(&format!("/api/op/{op}")).map_err(|_| UNAVAILABLE)?;
    let mut reply = agent
        .post(address.as_str())
        .header("authorization", format!("Bearer {}", conn.token))
        .header("x-chausar-workspace", ws)
        .send_json(input)
        .map_err(|_| UNAVAILABLE)?;
    let result: Value = reply.body_mut().read_json().map_err(|_| UNAVAILABLE)?;
    engine.while_connected(conn, || ()).ok_or(UNAVAILABLE)?;
    result.get("ok").cloned().ok_or(UNAVAILABLE)
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Management {
    Supported,
    List { workspace: Option<String>, target: Option<Target> },
    Install { workspace: String, target: Target, hindi: bool },
    Review { workspace: String, target: Target, id: String },
    Update { workspace: String, target: Target, id: String, choices: upgrade::Choices },
    Open { workspace: String, target: Target, id: String },
    Revoke { workspace: Option<String>, target: Option<Target>, id: String },
}

fn executable(platform: Platform) -> std::io::Result<PathBuf> {
    match platform {
        Platform::Linux => std::env::var_os("APPIMAGE").map(PathBuf::from),
        _ => None,
    }
    .map_or_else(std::env::current_exe, Ok)
}

fn launcher_access(
    engine: &Engine,
    conn: &Arc<Conn>,
    workspace: &str,
    grants: &[Grant],
) -> Result<LauncherAccess, &'static str> {
    let targets = grants.iter().map(Grant::input).collect::<Vec<_>>();
    let result =
        call(engine, conn, workspace, "dashboards.desktop_launcher_access", json!({ "targets": targets }))?;
    let access: LauncherAccess = serde_json::from_value(result).map_err(|_| UNAVAILABLE)?;
    if access.current.len() != grants.len() {
        return Err(UNAVAILABLE);
    }
    Ok(access)
}

#[tauri::command]
pub async fn desktop_page_manage(window: WebviewWindow, request: Management) -> Result<Value, &'static str> {
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if matches!(request, Management::Supported) {
            return Ok(json!(installed_platform().is_some_and(|p| p.folder().is_some())));
        }
        let platform = installed_platform().ok_or(UNAVAILABLE)?;
        let folder = platform.folder().ok_or(UNAVAILABLE)?;
        if !matches!(request, Management::List { .. }) && !window.is_focused().unwrap_or(false) {
            return Err(UNAVAILABLE);
        }
        let engine = app.state::<Arc<Engine>>();
        let registry = registry(&engine);
        let access = ACCESS.lock().map_err(|_| FAILED)?;
        let conn = engine.connection().ok_or(UNAVAILABLE)?;
        match &request {
            Management::Supported => unreachable!(),
            Management::List { workspace, target } => {
                let copies = registry
                    .list(workspace.as_deref(), target.as_ref(), |ws, grants| {
                        launcher_access(&engine, &conn, ws, grants)
                    })?
                    .into_iter()
                    .map(|(grant, current)| {
                        let title = launcher::name(&grant.title, &grant.id);
                        json!({"id": grant.id, "title": title, "workspace": grant.workspace, "current": current})
                    })
                    .collect::<Vec<_>>();
                Ok(json!(copies))
            }
            Management::Install { workspace, target, hindi } => {
                let view = call(
                    &engine,
                    &conn,
                    workspace,
                    "dashboards.desktop_page",
                    json!({ "target": target, "render": false }),
                )?;
                let field = |key| view[key].as_str().ok_or(FAILED).map(str::to_owned);
                let mut grant = Grant {
                    id: field("launcher")?,
                    scope: field("scope")?,
                    title: field("title")?,
                    target: target.clone(),
                    workspace: workspace.clone(),
                    hindi: *hindi,
                    approved: Default::default(),
                    revision: None,
                    ask_epoch: None,
                    owner: None,
                    shortcut: None,
                };
                let exe = executable(platform).map_err(|_| FAILED)?;
                if !exe.is_file() {
                    return Err(FAILED);
                }
                grant.shortcut =
                    Some(platform.write(&folder, &exe, &grant.id, &grant.title).map_err(|_| FAILED)?);
                if let Err(err) = registry.save(&grant) {
                    let _ = platform.remove(&folder, &grant.id, &grant.title, grant.shortcut.as_ref(), None);
                    return Err(err);
                }
                Ok(json!({"id": grant.id}))
            }
            Management::Review { workspace, target, id } | Management::Update { workspace, target, id, .. } => {
                let choices = match &request {
                    Management::Update { choices, .. } => Some(choices),
                    _ => None,
                };
                let result = upgrade::review(&registry, workspace, target, id, choices, |input| {
                    call(&engine, &conn, workspace, "dashboards.desktop_page", input)
                })?;
                if choices.is_some() {
                    app.state::<Windows>().0.lock().map_err(|_| FAILED)?.remove(id);
                    drop(access);
                    if let Some(page) = app.get_webview_window(&label(id)) {
                        let _ = page.close();
                    }
                }
                Ok(result)
            }
            Management::Open { workspace, target, id } => {
                let grant = registry.read_in(id, Some(workspace), Some(target))?;
                if grant.target.version != target.version {
                    return Err(UNAVAILABLE);
                }
                call(
                    &engine,
                    &conn,
                    workspace,
                    "dashboards.desktop_page",
                    json!({ "target": grant.input(), "render": false }),
                )?;
                drop(access);
                let handle = app.clone();
                let id = id.clone();
                app.run_on_main_thread(move || open(&handle, &id)).map_err(|_| FAILED)?;
                Ok(Value::Null)
            }
            Management::Revoke { workspace, target, id } => {
                let grant = registry.read_in(id, workspace.as_deref(), target.as_ref())?;
                let check = launcher_access(&engine, &conn, &grant.workspace, std::slice::from_ref(&grant))?;
                let fallback_exe = executable(platform).ok();
                let removed = registry.revoke(
                    &grant,
                    &check.account,
                    check.current[0],
                    platform,
                    &folder,
                    fallback_exe.as_deref(),
                )?;
                if let Ok(mut sessions) = app.state::<Windows>().0.lock() {
                    sessions.remove(id);
                }
                drop(access);
                if let Some(page) = app.get_webview_window(&label(id)) {
                    let _ = page.close();
                }
                Ok(json!({"removed": removed}))
            }
        }
    })
    .await
    .map_err(|_| FAILED)?
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum WindowRequest {
    View,
    Status,
    Decide { ability: Ability, allow: bool },
    Ask { question: String, request_id: String },
}

#[tauri::command]
pub async fn desktop_page_window(
    window: WebviewWindow,
    request: WindowRequest,
) -> Result<Value, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let app = window.app_handle();
        let id = selector(window.label()).ok_or(UNAVAILABLE)?;
        let changed = matches!(request, WindowRequest::Decide { .. } | WindowRequest::Ask { .. });
        if changed && !window.is_focused().unwrap_or(false) {
            return Err(UNAVAILABLE);
        }
        let engine = app.state::<Arc<Engine>>();
        let registry = registry(&engine);
        let windows = app.state::<Windows>();
        let _access = ACCESS.lock().map_err(|_| FAILED)?;
        let session = windows.0.lock().map_err(|_| FAILED)?.get(id).cloned().ok_or(UNAVAILABLE)?;
        let mut session = session.lock().map_err(|_| FAILED)?;
        let conn = engine.connection().ok_or(UNAVAILABLE)?;
        if !session.accepts(&conn.url) {
            return Err(UNAVAILABLE);
        }
        let mut grant = registry.read(id)?;
        if matches!(request, WindowRequest::View)
            && grant.needs_owner()
            && let Ok(access) =
                launcher_access(&engine, &conn, &grant.workspace, std::slice::from_ref(&grant))
        {
            registry.remember_owner(&mut grant, &access.account, access.current[0]);
        }
        window::respond(
            &registry,
            &mut session,
            &mut grant,
            request,
            |ws, op, input| call(&engine, &conn, ws, op, input),
            |message| crate::notify::page_answer(app, message),
        )
    })
    .await
    .map_err(|_| FAILED)?
}

pub fn closed(window: &tauri::Window) {
    if let Some(id) = selector(window.label())
        && let Ok(mut sessions) = window.state::<Windows>().0.lock()
    {
        sessions.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn management_can_address_a_saved_copy_without_a_current_workspace() {
        let list = serde_json::from_value::<Management>(json!({"kind": "list"})).unwrap();
        assert!(matches!(list, Management::List { workspace: None, target: None }));
        let id = "pageapp_0123456789abcdef0123456789abcdef";
        let revoke = serde_json::from_value::<Management>(json!({"kind": "revoke", "id": id})).unwrap();
        assert!(matches!(
            revoke,
            Management::Revoke { workspace: None, target: None, id: saved } if saved == id
        ));
    }

    #[test]
    fn linked_window_cannot_follow_a_change_of_engine_origin() {
        let session = Session { origin: Some("http://127.0.0.1:4680".into()), ..Default::default() };
        assert!(session.accepts("http://127.0.0.1:4680/"));
        for address in [
            "http://127.0.0.1:4681",
            "http://[::1]:4680",
            "https://127.0.0.1:4680",
            "http://127.0.0.1:4680/login",
            "http://user@127.0.0.1:4680",
            "http://127.0.0.1:4680?other",
            "http://127.0.0.1:4680#other",
            "http://team.example.invalid",
        ] {
            assert!(!session.accepts(address), "{address}");
        }
        assert!(local_url("http://team.example.invalid").is_err());
        assert!(local_url("https://team.example.invalid").is_err());
    }

    #[test]
    fn permissions_start_empty_and_deferral_is_for_one_open_window() {
        let mut first = Session::default();
        let mut approved = BTreeSet::new();
        assert_eq!(first.state(&approved, Ability::Ask), "undecided");
        first.deferred.insert(Ability::Ask);
        assert_eq!(first.state(&approved, Ability::Ask), "deferred");
        assert_eq!(first.state(&approved, Ability::Notify), "undecided");
        assert_eq!(Session::default().state(&approved, Ability::Ask), "undecided");
        approved.insert(Ability::Notify);
        assert_eq!(Session::default().state(&approved, Ability::Notify), "allowed");
        assert!(selector("main-page-app-pageapp_0123456789abcdef0123456789abcdef").is_none());
        assert!(!shell_url(&Url::parse("https://chausar-page.localhost/index.html").unwrap()));
        assert!(!shell_url(&Url::parse("chausar-page://localhost/index.html?redirect=1").unwrap()));
    }
}
