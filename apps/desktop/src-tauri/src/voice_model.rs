//! Offline speech setup. Only an explicit native file selection can reach the
//! local owner's engine. The webview sees a one-use number, never a path.
use crate::engine::Conn;
use crate::local_picker::{PICKER, call, current, idle};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tauri::WebviewWindow;
use tauri_plugin_dialog::{DialogExt, FilePath};

type Result<T> = std::result::Result<T, &'static str>;
const MODEL: &str = "model:whisper-base";
const TTL: Duration = Duration::from_secs(30);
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
