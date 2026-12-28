//! A link may select a local installation on the attached engine. It never
//! chooses a connection, a workspace, a dashboard or a webview URL.
use super::{
    ACCESS, Conn, Engine, Session, Windows, call, create, installed_platform, label, local_url, registry,
    shell_url, valid_id,
};
use crate::deep_link;
use std::collections::btree_map::Entry;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

pub fn open_link(app: &AppHandle, link: &str) {
    let Some(conn) = app.state::<Arc<Engine>>().connection() else { return };
    let Ok(url) = local_url(&conn.url) else { return };
    let origin = url.origin().ascii_serialization();
    let Some(id) = deep_link::page_app(link, &origin) else { return };
    checked_open(app, id, conn, Some(origin));
}

pub fn open(app: &AppHandle, id: &str) {
    if !valid_id(id) || installed_platform().is_none() {
        return;
    }
    if app.get_webview_window(&label(id)).is_some() {
        if let Some(conn) = app.state::<Arc<Engine>>().connection() {
            checked_open(app, id, conn, None);
        }
        return;
    }
    // A native shortcut can still show its own unavailable/reinstall message.
    let windows = app.state::<Windows>();
    let Ok(mut sessions) = windows.0.lock() else { return };
    sessions.insert(id.to_owned(), Arc::default());
    drop(sessions);
    create(app, id);
}

fn checked_open(app: &AppHandle, id: &str, conn: Arc<Conn>, origin: Option<String>) {
    if installed_platform().is_none() {
        return;
    }
    let windows = app.state::<Windows>();
    let Ok(sessions) = windows.0.lock() else { return };
    let existing = sessions.get(id).cloned();
    drop(sessions);
    let app = app.clone();
    let engine = app.state::<Arc<Engine>>().inner().clone();
    let id = id.to_owned();
    drop(tauri::async_runtime::spawn_blocking(move || {
        let Ok(_access) = ACCESS.lock() else { return };
        let check = |ws: &str, op: &str, input| call(&engine, &conn, ws, op, input);
        if registry(&engine).check_open(&id, check).is_err() {
            return;
        }
        // Revocation and close both remove the session. A queued open must
        // never bring it back or focus a later window with the same label.
        let session = if let Some(session) = existing {
            let Ok(mut state) = session.lock() else { return };
            if !state.accepts(&conn.url) {
                return;
            }
            if origin.is_some() {
                state.origin = origin;
            }
            drop(state);
            session
        } else {
            let windows = app.state::<Windows>();
            let Ok(mut sessions) = windows.0.lock() else { return };
            let Entry::Vacant(entry) = sessions.entry(id.clone()) else { return };
            entry.insert(Arc::new(Mutex::new(Session { origin, ..Default::default() }))).clone()
        };
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let windows = handle.state::<Windows>();
            let window = handle.get_webview_window(&label(&id));
            let Ok(mut sessions) = windows.0.lock() else { return };
            if !sessions.get(&id).is_some_and(|current| Arc::ptr_eq(current, &session)) {
                return;
            }
            if engine.while_connected(&conn, || ()).is_none() {
                if window.is_none() {
                    sessions.remove(&id);
                }
                return;
            }
            drop(sessions);
            if let Some(window) = window {
                if window.url().is_ok_and(|url| shell_url(&url)) {
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            } else {
                create(&handle, &id);
            }
        });
    }));
}
