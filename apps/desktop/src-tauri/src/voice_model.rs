//! Offline speech setup. Only an explicit native file selection can reach the
//! local owner's engine. The webview sees a one-use number, never a path.
use crate::engine::{Conn, Engine};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath};

type Result<T> = std::result::Result<T, &'static str>;
const MODEL: &str = "model:whisper-base";
const TTL: Duration = Duration::from_secs(30);
static PICKER: Mutex<()> = Mutex::new(());
static SERIAL: AtomicU32 = AtomicU32::new(1);
static CHOSEN: Mutex<Option<Choice>> = Mutex::new(None);

struct Choice {
    ticket: u32,
    window: String,
    workspace: String,
    conn: Conn,
    path: PathBuf,
    when: Instant,
}

impl Choice {
    fn check(&self, current: &Conn) -> Result<()> {
        if self.conn != *current || self.when.elapsed() >= TTL {
            return Err("changed");
        }
        Ok(())
    }
}

fn local(url: &str) -> bool {
    url.strip_prefix("http://127.0.0.1:")
        .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u16>().is_ok_and(|p| p != 0))
}

fn current(window: &WebviewWindow, server: &str) -> Result<Conn> {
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
fn call(conn: &Conn, workspace: &str, op: &str, input: Value) -> Result<Value> {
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

fn idle(conn: &Conn, workspace: &str) -> Result<()> {
    let sessions = call(conn, workspace, "computer.sessions", json!({}))?;
    if !sessions["active"].as_array().is_some_and(Vec::is_empty) {
        return Err("busy");
    }
    Ok(())
}

// Opening the native sheet never imports anything. A still-mounted setup
// screen completes the second step automatically in the original workspace.
#[tauri::command]
pub async fn choose_voice_model(
    window: WebviewWindow,
    server: String,
    workspace: String,
    hindi: bool,
) -> Result<Option<u32>> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = PICKER.try_lock().map_err(|_| "busy")?;
        let conn = current(&window, &server)?;
        idle(&conn, &workspace)?;
        *CHOSEN.lock().map_err(|_| "busy")? = None;
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(if hindi {
                "Whisper के लिए ggml-base.bin चुनें"
            } else {
                "Choose ggml-base.bin for Whisper"
            })
            .add_filter("Whisper base", &["bin"])
            .blocking_pick_file();
        let Some(selected) = selected else { return Ok(None) };
        let FilePath::Path(path) = selected else { return Err("invalid") };
        if !path.is_absolute() || path.to_str().is_none() {
            return Err("invalid");
        }
        let ticket = SERIAL.fetch_add(1, Ordering::Relaxed);
        *CHOSEN.lock().map_err(|_| "busy")? = Some(Choice {
            ticket,
            window: window.label().into(),
            workspace,
            conn,
            path,
            when: Instant::now(),
        });
        Ok(Some(ticket))
    })
    .await
    .map_err(|_| "failed")?
}

fn take(slot: &mut Option<Choice>, ticket: u32, label: &str, workspace: &str) -> Result<Choice> {
    if !slot.as_ref().is_some_and(|p| p.ticket == ticket && p.window == label && p.workspace == workspace) {
        return Err("changed");
    }
    slot.take().filter(|p| p.when.elapsed() < TTL).ok_or("changed")
}

#[tauri::command]
pub async fn finish_voice_model(
    window: WebviewWindow,
    server: String,
    workspace: String,
    ticket: u32,
    install: bool,
) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let choice = {
            let mut slot = CHOSEN.lock().map_err(|_| "busy")?;
            take(&mut slot, ticket, window.label(), &workspace)?
        };
        if !install {
            return Ok(());
        }
        choice.check(&current(&window, &server)?)?;
        idle(&choice.conn, &workspace)?;
        choice.check(&current(&window, &server)?)?;
        // The engine enforces a bounded regular file and the pinned SHA-256.
        call(&choice.conn, &workspace, "content.tool_add_file", json!({"name":MODEL,"path":choice.path}))?;
        Ok(())
    })
    .await
    .map_err(|_| "failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen() -> Choice {
        Choice {
            ticket: 1,
            window: "main".into(),
            workspace: "ws_1".into(),
            conn: Conn {
                url: "http://127.0.0.1:4301".into(),
                token: "fake".into(),
                pid: 2,
                version: "test".into(),
            },
            path: "fixture.bin".into(),
            when: Instant::now(),
        }
    }

    #[test]
    fn selection_does_not_follow_restarts_or_a_different_engine() {
        let choice = chosen();
        let original = &choice.conn;
        assert!(choice.check(original).is_ok());
        for changed in [
            Conn { pid: 99, ..original.clone() },
            Conn { token: "other".into(), ..original.clone() },
            Conn { url: "http://127.0.0.1:1234".into(), ..original.clone() },
        ] {
            assert!(choice.check(&changed).is_err());
        }
    }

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

    #[test]
    fn only_original_window_and_workspace_can_consume_a_fresh_selection_once() {
        let mut slot = Some(chosen());
        assert!(take(&mut slot, 1, "main-2", "ws_1").is_err());
        assert!(take(&mut slot, 1, "main", "ws_2").is_err());
        assert!(take(&mut slot, 2, "main", "ws_1").is_err());
        assert!(take(&mut slot, 1, "main", "ws_1").is_ok());
        assert!(take(&mut slot, 1, "main", "ws_1").is_err());
        let mut expired = chosen();
        expired.when -= TTL;
        assert!(take(&mut Some(expired), 1, "main", "ws_1").is_err());
    }
}
