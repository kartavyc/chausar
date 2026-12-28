//! Native selection is restricted to the focused application and the original local engine.
use crate::engine::{Conn, Engine};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath};

type Result<T> = std::result::Result<T, &'static str>;
pub(super) static PICKER: Mutex<()> = Mutex::new(());

fn local(url: &str) -> bool {
    url.strip_prefix("http://127.0.0.1:")
        .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u16>().is_ok_and(|p| p != 0))
}

pub(super) fn current(window: &WebviewWindow, server: &str) -> Result<Conn> {
    if !local(server)
        || !window.url().is_ok_and(|url| crate::permissions::local(window.label(), &url))
        || !window.is_visible().unwrap_or(false)
        || !window.is_focused().unwrap_or(false)
    {
        return Err("changed");
    }
    window.state::<Arc<Engine>>().conn().filter(|conn| conn.url == server).ok_or("changed")
}

// Use the captured connection only. No proxy, redirect, response text, or
// filesystem error from a different server can cross this boundary.
pub(super) fn call(conn: &Conn, workspace: &str, op: &str, input: Value) -> Result<Value> {
    if !local(&conn.url)
        || workspace.is_empty()
        || !workspace.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("changed");
    }
    let client = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(45)))
        .max_redirects(0)
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .new_agent();
    let mut response = client
        .post(format!("{}/api/op/{op}", conn.url))
        .header("authorization", format!("Bearer {}", conn.token))
        .header("x-chausar-workspace", workspace)
        .send_json(input)
        .map_err(|_| "failed")?;
    if response.status().is_redirection() {
        return Err("changed");
    }
    let body: Value = response.body_mut().read_json().map_err(|_| "failed")?;
    if response.status().is_success()
        && let Some(result) = body.get("ok")
    {
        return Ok(result.clone());
    }
    match body["error"]["code"].as_str() {
        Some("denied" | "invalid_input") => Err("invalid"),
        _ => Err("failed"),
    }
}

pub(super) fn idle(conn: &Conn, workspace: &str) -> Result<()> {
    let sessions = call(conn, workspace, "computer.sessions", json!({}))?;
    if !sessions["active"].as_array().is_some_and(Vec::is_empty) {
        return Err("busy");
    }
    Ok(())
}

// A selected path is shown for review. Only the separate, revision-checked
// owner operation can grant access to a team.
#[tauri::command]
pub async fn choose_channel_folder(
    window: WebviewWindow,
    server: String,
    workspace: String,
    hindi: bool,
) -> Result<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = PICKER.try_lock().map_err(|_| "busy")?;
        let conn = current(&window, &server)?;
        idle(&conn, &workspace)?;
        if current(&window, &server)? != conn {
            return Err("changed");
        }
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(if hindi {
                "टीम के साथ साझा करने के लिए फ़ोल्डर चुनें"
            } else {
                "Choose a folder to review for this team"
            })
            .blocking_pick_folder();
        let Some(selected) = selected else { return Ok(None) };
        let FilePath::Path(path) = selected else { return Err("invalid") };
        if !path.is_absolute() || current(&window, &server)? != conn {
            return Err("changed");
        }
        idle(&conn, &workspace)?;
        if current(&window, &server)? != conn {
            return Err("changed");
        }
        path.into_os_string().into_string().map(Some).map_err(|_| "invalid")
    })
    .await
    .map_err(|_| "failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_local_address_only() {
        assert!(local("http://127.0.0.1:4301"));
        for bad in [
            "https://127.0.0.1:1234",
            "http://127.0.0.1:1234@elsewhere.test",
            "http://localhost:1234",
            "http://127.0.0.1:2/",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:+81",
        ] {
            assert!(!local(bad));
        }
    }
}
