//! Use the engine's regular one-use invitation review in a private web window.
//! This origin has no desktop capabilities, initialization script or saved host login.
use super::{Children, Result, Running};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WindowEvent};

static WINDOWS: AtomicU32 = AtomicU32::new(1);

pub(super) struct Session {
    app: AppHandle,
    label: String,
    pairing: String,
    pub(super) workspace: String,
    active: Arc<AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        let app = self.app.clone();
        let label = self.label.clone();
        let _ = self.app.run_on_main_thread(move || {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.destroy();
            }
        });
    }
}

pub(super) struct Launch {
    label: String,
    active: Arc<AtomicBool>,
    review: Option<Url>,
}

fn review(origin: &str, code: &str) -> Result<Url> {
    if code.len() != 9
        || !code.bytes().enumerate().all(|(i, b)| if i == 4 { b == b'-' } else { b.is_ascii_alphanumeric() })
    {
        return Err("open");
    }
    Url::parse(&format!("{origin}/pair#code={code}")).map_err(|_| "open")
}

impl Running {
    pub(super) fn invite(&mut self, workspace: &str) -> Result<(String, Url)> {
        if !self.rooms()?.iter().any(|room| room.id == workspace) {
            return Err("changed");
        }
        let invitation = self
            .process
            .post("/api/op/devices.pair_start", json!({"role":"member","minutes":1,"workspaces":[workspace]}))
            .ok_or("open")?;
        if invitation["role"] != "member" || invitation["workspaces"] != json!([workspace]) {
            return Err("open");
        }
        let pairing = invitation["id"].as_str().ok_or("open")?.to_owned();
        let url = review(self.process.origin(), invitation["code"].as_str().ok_or("open")?)?;
        Ok((pairing, url))
    }

    pub(super) fn prepare(&mut self, app: &AppHandle, workspace: String) -> Result<Launch> {
        if let Some(session) = &self.review {
            if session.workspace != workspace {
                return Err("close");
            }
            return Ok(Launch { label: session.label.clone(), active: session.active.clone(), review: None });
        }
        let (pairing, url) = self.invite(&workspace)?;
        let label = format!("local-engine-{}", WINDOWS.fetch_add(1, Ordering::Relaxed));
        let active = Arc::new(AtomicBool::new(true));
        self.review = Some(Session {
            app: app.clone(),
            label: label.clone(),
            pairing,
            workspace,
            active: active.clone(),
        });
        Ok(Launch { label, active, review: Some(url) })
    }

    pub(super) fn close_review(&mut self) {
        let Some(session) = self.review.take() else { return };
        let id = session.pairing.clone();
        drop(session);
        self.retire(&id);
    }

    pub(super) fn retire(&mut self, id: &str) {
        // Cancel before looking for a redemption so a late Join cannot race the lookup.
        let _ = self.process.post("/api/op/devices.pair_cancel", json!({"id":id}));
        if let Some(devices) = self.process.post("/api/op/devices.list", json!({}))
            && let Some(device) = devices
                .as_array()
                .and_then(|list| list.iter().find(|d| d["pairing_id"] == id && d["revoked_at"].is_null()))
            && let Some(device_id) = device["id"].as_str()
        {
            let _ = self.process.post("/api/op/devices.revoke", json!({"id":device_id}));
        }
    }
}

fn closed(app: AppHandle, active: Arc<AtomicBool>) {
    active.store(false, Ordering::Release);
    drop(tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Children>();
        if let Ok(mut registry) = state.registry.lock() {
            for child in registry.live.values_mut() {
                if child.review.as_ref().is_some_and(|session| Arc::ptr_eq(&session.active, &active)) {
                    child.close_review();
                }
            }
        }
    }));
}

impl Launch {
    pub(super) fn open(self, app: &AppHandle, check: impl FnOnce() -> Result<()>) -> Result<()> {
        let Self { label, active, review } = self;
        if let Err(reason) = check() {
            if review.is_some() {
                closed(app.clone(), active);
            }
            return Err(reason);
        }
        if !active.load(Ordering::Acquire) {
            return Err("changed");
        }
        let Some(url) = review else {
            let window = app.get_webview_window(&label).ok_or("changed")?;
            let _ = window.unminimize();
            return window.set_focus().map_err(|_| "open");
        };
        let origin = url.origin();
        let live = active.clone();
        let window = crate::webview(app, &label, WebviewUrl::External(url))
            .title("Chausar")
            .inner_size(1024.0, 720.0)
            .incognito(true)
            .on_navigation(move |url| {
                live.load(Ordering::Acquire)
                    && url.scheme() == "http"
                    && url.origin() == origin
                    && url.username().is_empty()
                    && url.password().is_none()
            })
            .on_permission_request(|_, _| tauri::webview::PermissionResponse::Deny)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_download(|_, _| false)
            .build();
        let Ok(window) = window else {
            closed(app.clone(), active);
            return Err("open");
        };
        if !active.load(Ordering::Acquire) {
            let _ = window.destroy();
            return Err("changed");
        }
        let handle = app.clone();
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                closed(handle.clone(), active.clone());
            }
        });
        Ok(())
    }
}

#[test]
fn review_is_an_unprivileged_single_origin_pairing_page() {
    let origin = "http://127.0.0.1:49123";
    let url = review(origin, "ABCD-1234").unwrap();
    assert_eq!(url.as_str(), "http://127.0.0.1:49123/pair#code=ABCD-1234");
    assert!(!crate::permissions::local("local-engine-1", &url));
    assert!(!crate::permissions::local("local-engine-1", &Url::parse("tauri://localhost").unwrap()));
    for invalid in ["abcd&1234", "ABCD-1234&token=x", "abcd#1234", ""] {
        assert!(review(origin, invalid).is_err());
    }
}
